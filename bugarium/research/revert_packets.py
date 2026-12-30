#!/usr/bin/env python3
"""Collect resumable GitHub review packets for explicit revert pairs."""

from __future__ import annotations

import argparse
import concurrent.futures
import csv
import json
import re
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent
DB_PATH = ROOT / "packets.sqlite"
CSV_PATH = ROOT / "reverts.csv"
LIMIT = 1050
WORKERS = 4
MIN_INTERVAL = 0.18
_rate_lock = threading.Lock()
_last_call = 0.0


def api(repo: str, sha: str) -> dict:
    """Fetch one commit, pacing requests and retrying transient failures."""
    global _last_call
    args = ["gh", "api", f"repos/{repo}/commits/{sha}"]
    last = ""
    for attempt in range(7):
        with _rate_lock:
            delay = MIN_INTERVAL - (time.monotonic() - _last_call)
            if delay > 0:
                time.sleep(delay)
            _last_call = time.monotonic()
        proc = subprocess.run(args, capture_output=True, text=True)
        if proc.returncode == 0:
            try:
                data = json.loads(proc.stdout)
                if isinstance(data, dict) and data.get("sha"):
                    return data
                last = "response missing commit SHA"
            except ValueError as exc:
                last = f"invalid JSON: {exc}"
        else:
            last = (proc.stderr or proc.stdout).strip()[-1200:]
        # Authentication, permission, and not-found errors are not transient.
        if re.search(r"\b(401|403|404|422)\b|Not Found|Resource not accessible", last, re.I):
            break
        time.sleep(min(2 ** attempt, 30))
    raise RuntimeError(f"{repo}@{sha}: {last}")


def init(db):
    db.execute("""CREATE TABLE IF NOT EXISTS packets (
        repo TEXT NOT NULL, revert_sha TEXT NOT NULL, original_sha TEXT NOT NULL,
        original_message TEXT, revert_message TEXT, original_files TEXT,
        revert_files TEXT, pr_text TEXT, issue_refs TEXT, paths TEXT,
        test_paths TEXT, original_truncated INTEGER, revert_truncated INTEGER,
        status TEXT NOT NULL DEFAULT 'pending', error TEXT, updated TEXT,
        PRIMARY KEY(repo,revert_sha))""")
    db.execute("""CREATE TABLE IF NOT EXISTS packet_fetches (
        repo TEXT NOT NULL, sha TEXT NOT NULL, message TEXT, files TEXT,
        file_count INTEGER, truncated INTEGER, status TEXT NOT NULL,
        error TEXT, updated TEXT, PRIMARY KEY(repo,sha))""")
    # A single revert SHA can point at more than one original SHA in the source
    # data. Keep packets canonical by repo/revert SHA, and retain every pair here.
    db.execute("""CREATE TABLE IF NOT EXISTS packet_pairs (
        repo TEXT NOT NULL, revert_sha TEXT NOT NULL, original_sha TEXT NOT NULL,
        original_message TEXT, revert_message TEXT, original_files TEXT,
        revert_files TEXT, pr_text TEXT, issue_refs TEXT, paths TEXT, test_paths TEXT,
        original_truncated INTEGER, revert_truncated INTEGER, status TEXT NOT NULL,
        PRIMARY KEY(repo,revert_sha,original_sha))""")
    db.commit()


def commit_message(data):
    return ((data.get("commit") or {}).get("message") or "")


def files_payload(data):
    # Preserve the complete GitHub file objects (including patch, status,
    # previous_filename, additions/deletions, etc.) and explicit truncation.
    files = data.get("files") or []
    truncated = bool(data.get("files_truncated", False)) or len(files) >= 300
    return json.dumps(files, ensure_ascii=False), len(files), int(truncated)


def fetch_worker(job):
    repo, sha = job
    try:
        data = api(repo, sha)
        files, count, truncated = files_payload(data)
        return repo, sha, commit_message(data), files, count, truncated, None
    except Exception as exc:
        return repo, sha, None, None, None, None, str(exc)


def load_pr_text(repo, original, revert, pulls_db):
    # Exact merge-SHA matches and bodies that explicitly mention either commit.
    sha_prefixes = {original, revert}
    rows = pulls_db.execute(
        "SELECT number,title,body,sha FROM pulls WHERE repo=? AND "
        "(sha IN (?,?) OR body LIKE ? OR body LIKE ?)",
        (repo, original, revert, f"%{original}%", f"%{revert}%"),
    ).fetchall()
    out = []
    for number, title, body, sha in rows:
        out.append({"number": number, "title": title or "", "sha": sha or "",
                    "body": body or ""})
    return json.dumps(out, ensure_ascii=False)


def refs_and_paths(original_msg, revert_msg, original_files, revert_files):
    messages = f"{original_msg}\n{revert_msg}"
    refs = sorted(set(re.findall(
        r"(?i)(?:#(\d+)|\b([A-Z][A-Z0-9_.-]+/\w+#\d+)\b)", messages
    )))
    issue_refs = sorted({a or b for a, b in refs})
    files = json.loads(original_files or "[]") + json.loads(revert_files or "[]")
    paths = sorted({f.get("filename", "") for f in files if f.get("filename")})
    tests = sorted(p for p in paths if re.search(
        r"(^|/)(tests?|specs?)(/|$)|(^|[._-])(test|spec)[._-]|_test\.", p, re.I
    ))
    return json.dumps(issue_refs), json.dumps(paths), json.dumps(tests)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--csv", type=Path, default=CSV_PATH)
    parser.add_argument("--db", type=Path, default=DB_PATH)
    parser.add_argument("--limit", type=int, default=LIMIT)
    args = parser.parse_args()
    with args.csv.open(newline="", encoding="utf-8") as f:
        rows = list(csv.DictReader(f))
    if not rows:
        raise SystemExit("reverts CSV has no rows")

    import sqlite3
    db = sqlite3.connect(args.db)
    db.execute("PRAGMA journal_mode=WAL")
    init(db)
    pairs = []
    for row in rows:
        repo = row["repo"].strip()
        original = row["original"].rstrip("/").rsplit("/", 1)[-1]
        revert = row["revert"].rstrip("/").rsplit("/", 1)[-1]
        pairs.append((repo, original, revert))
        db.execute("""INSERT INTO packets(repo,revert_sha,original_sha,status)
            VALUES(?,?,?,'pending') ON CONFLICT(repo,revert_sha) DO UPDATE SET
            original_sha=excluded.original_sha""", (repo, revert, original))
    db.commit()

    needed = sorted({(repo, sha) for repo, original, revert in pairs
                     for sha in (original, revert)
                     if not db.execute(
                         "SELECT 1 FROM packet_fetches WHERE repo=? AND sha=? AND status='ok'",
                         (repo, sha)).fetchone()})
    complete_cached = db.execute(
        "SELECT COUNT(*) FROM packet_fetches WHERE status='ok'").fetchone()[0]
    if complete_cached + len(needed) > args.limit:
        raise SystemExit(f"request budget exceeded: cached {complete_cached}, "
                         f"needed {len(needed)}, limit {args.limit}")
    print(f"CSV rows: {len(pairs)}; unique commits to fetch: {len(needed)}; "
          f"cached successful commits: {complete_cached}; budget: {args.limit}", flush=True)

    with concurrent.futures.ThreadPoolExecutor(max_workers=WORKERS) as pool:
        for result in pool.map(fetch_worker, needed):
            repo, sha, message, files, count, truncated, error = result
            with db:
                if error:
                    db.execute("""INSERT INTO packet_fetches
                        (repo,sha,status,error,updated) VALUES(?,?,'error',?,CURRENT_TIMESTAMP)
                        ON CONFLICT(repo,sha) DO UPDATE SET status='error',error=excluded.error,
                        updated=excluded.updated""", (repo, sha, error))
                else:
                    db.execute("""INSERT INTO packet_fetches
                        (repo,sha,message,files,file_count,truncated,status,updated)
                        VALUES(?,?,?,?,?,?,'ok',CURRENT_TIMESTAMP)
                        ON CONFLICT(repo,sha) DO UPDATE SET message=excluded.message,
                        files=excluded.files,file_count=excluded.file_count,
                        truncated=excluded.truncated,status='ok',error=NULL,updated=excluded.updated""",
                        (repo, sha, message, files, count, truncated))
            print(f"{repo}@{sha[:10]}: {'ERROR '+error if error else f'{count} files' + (' (truncated)' if truncated else '')}",
                  flush=True)

    pulls_db = sqlite3.connect(f"file:{(ROOT / 'pulls.sqlite').resolve()}?mode=ro", uri=True)
    for repo, original, revert in pairs:
        a = db.execute("SELECT message,files,truncated,status,error FROM packet_fetches WHERE repo=? AND sha=?",
                       (repo, original)).fetchone()
        r = db.execute("SELECT message,files,truncated,status,error FROM packet_fetches WHERE repo=? AND sha=?",
                       (repo, revert)).fetchone()
        if not a or not r or a[3] != "ok" or r[3] != "ok":
            err = "; ".join(x for x in ((a and a[4]) if a and a[3] != "ok" else None,
                                        (r and r[4]) if r and r[3] != "ok" else None) if x)
            db.execute("UPDATE packets SET status='error',error=? WHERE repo=? AND revert_sha=?",
                       (err or "commit fetch incomplete", repo, revert))
            db.execute("""INSERT INTO packet_pairs(repo,revert_sha,original_sha,status)
                VALUES(?,?,?,'error') ON CONFLICT(repo,revert_sha,original_sha)
                DO UPDATE SET status='error'""", (repo, revert, original))
            continue
        pr_text = load_pr_text(repo, original, revert, pulls_db)
        refs, paths, tests = refs_and_paths(a[0], r[0], a[1], r[1])
        db.execute("""UPDATE packets SET original_message=?,revert_message=?,
            original_files=?,revert_files=?,pr_text=?,issue_refs=?,paths=?,test_paths=?,
            original_truncated=?,revert_truncated=?,status='ok',error=NULL,updated=CURRENT_TIMESTAMP
            WHERE repo=? AND revert_sha=?""",
            (a[0], r[0], a[1], r[1], pr_text, refs, paths, tests, a[2], r[2], repo, revert))
        db.execute("""INSERT INTO packet_pairs
            (repo,revert_sha,original_sha,original_message,revert_message,original_files,
             revert_files,pr_text,issue_refs,paths,test_paths,original_truncated,
             revert_truncated,status)
            VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,'ok')
            ON CONFLICT(repo,revert_sha,original_sha) DO UPDATE SET
             original_message=excluded.original_message,revert_message=excluded.revert_message,
             original_files=excluded.original_files,revert_files=excluded.revert_files,
             pr_text=excluded.pr_text,issue_refs=excluded.issue_refs,paths=excluded.paths,
             test_paths=excluded.test_paths,original_truncated=excluded.original_truncated,
             revert_truncated=excluded.revert_truncated,status='ok'""",
            (repo, revert, original, a[0], r[0], a[1], r[1], pr_text, refs, paths, tests, a[2], r[2]))
    db.commit()
    pulls_db.close()

    total = len(pairs)
    ok = db.execute("SELECT COUNT(*) FROM packets WHERE status='ok'").fetchone()[0]
    errors = db.execute("SELECT COUNT(*) FROM packets WHERE status!='ok'").fetchone()[0]
    pair_ok = db.execute("SELECT COUNT(*) FROM packet_pairs WHERE status='ok'").fetchone()[0]
    pair_errors = db.execute("SELECT COUNT(*) FROM packet_pairs WHERE status!='ok'").fetchone()[0]
    fetched = db.execute("SELECT COUNT(*) FROM packet_fetches WHERE status='ok'").fetchone()[0]
    failed_fetches = db.execute("SELECT COUNT(*) FROM packet_fetches WHERE status!='ok'").fetchone()[0]
    pr_matches = db.execute("SELECT COUNT(*) FROM packets WHERE status='ok' AND pr_text!='[]'").fetchone()[0]
    trunc = db.execute("SELECT COUNT(*) FROM packets WHERE status='ok' AND (original_truncated OR revert_truncated)").fetchone()[0]
    print(json.dumps({"csv_rows": total, "unique_packets_ok": ok, "packets_error": errors,
                      "pair_rows_ok": pair_ok, "pair_rows_error": pair_errors,
                      "unique_commit_fetches_ok": fetched, "commit_fetch_errors": failed_fetches,
                      "packets_with_local_pr_text": pr_matches, "packets_with_file_truncation": trunc},
                     indent=2))
    db.close()
    return 0 if errors == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
