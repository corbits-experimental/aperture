#!/usr/bin/env python3
"""Resumable inventory of public, merged GitHub pull requests using gh GraphQL."""

from __future__ import annotations

import argparse
import json
import re
import sqlite3
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

QUERY = """
query($owner:String!, $name:String!, $after:String) {
  repository(owner:$owner, name:$name) {
    pullRequests(states:MERGED, first:100, after:$after) {
      totalCount
      pageInfo { hasNextPage endCursor }
      nodes {
        number title body mergedAt
        mergeCommit { oid }
      }
    }
  }
  rateLimit { cost remaining resetAt }
}
"""

FIX_WORDS = re.compile(r"\b(fix(?:es|ed)?|bug(?:s)?|patch(?:es|ed)?|correct(?:s|ed|ion)?)\b", re.I)
REGRESSION_WORDS = re.compile(r"\b(regression|regress(?:es|ed|ion)?|revert(?:s|ed)?|backslide)\b", re.I)
CHURN_WORDS = re.compile(r"\b(chore|refactor|cleanup|clean[- ]up|format(?:ting)?|rename|bump|update dependencies)\b", re.I)


def classify(title: str, body: str) -> str:
    text = f"{title or ''}\n{body or ''}"
    if REGRESSION_WORDS.search(text):
        return "regression"
    if FIX_WORDS.search(text):
        return "fix"
    if CHURN_WORDS.search(title or ""):
        return "churn"
    return "other"


def gql(owner: str, name: str, after: str | None) -> dict:
    args = ["gh", "api", "graphql", "-f", f"query={QUERY}", "-F", f"owner={owner}",
            "-F", f"name={name}"]
    if after is not None:
        args += ["-F", f"after={after}"]
    last = None
    for attempt in range(6):
        proc = subprocess.run(args, text=True, capture_output=True)
        if proc.returncode == 0:
            try:
                result = json.loads(proc.stdout)
                if not result.get("errors"):
                    return result["data"]
                last = "GraphQL errors: " + json.dumps(result["errors"])
            except (ValueError, KeyError) as exc:
                last = f"invalid/truncated JSON: {exc}; {proc.stdout[-500:]}"
        else:
            last = proc.stderr.strip() or proc.stdout[-500:]
        time.sleep(min(2 ** attempt, 30))
    raise RuntimeError(f"GraphQL request failed after retries: {last}")


def init(db: sqlite3.Connection) -> None:
    db.execute("""CREATE TABLE IF NOT EXISTS pulls (
        repo TEXT NOT NULL, number INTEGER NOT NULL, title TEXT, body TEXT,
        merged TEXT, sha TEXT, kind TEXT, PRIMARY KEY(repo, number))""")
    db.execute("""CREATE TABLE IF NOT EXISTS pull_inventory_progress (
        repo TEXT PRIMARY KEY, cursor TEXT, total INTEGER, pages INTEGER NOT NULL DEFAULT 0,
        scanned INTEGER NOT NULL DEFAULT 0, complete INTEGER NOT NULL DEFAULT 0,
        updated TEXT)""")
    db.execute("""CREATE TABLE IF NOT EXISTS pull_inventory_pages (
        repo TEXT NOT NULL, page INTEGER NOT NULL, end_cursor TEXT, total INTEGER NOT NULL,
        nodes INTEGER NOT NULL, recorded TEXT NOT NULL, PRIMARY KEY(repo,page))""")
    db.commit()


def inventory(db: sqlite3.Connection, repo: str, max_points: int) -> dict:
    owner, name = repo.split("/", 1)
    row = db.execute("SELECT cursor,pages,scanned,complete FROM pull_inventory_progress WHERE repo=?",
                     (repo,)).fetchone()
    cursor, pages, scanned, complete = row if row else (None, 0, 0, 0)
    if complete:
        cursor, pages, scanned = None, 0, 0
    cost_used = 0
    # A completed repository is checked against GitHub's current total before reuse.
    while True:
        data = gql(owner, name, cursor)
        rate = data["rateLimit"]
        cost_used += int(rate.get("cost") or 0)
        if cost_used > max_points:
            raise RuntimeError(f"{repo}: stopped at {cost_used} GraphQL points, budget {max_points}")
        prs = data["repository"]["pullRequests"]
        total = prs["totalCount"]
        info = prs["pageInfo"]
        nodes = prs["nodes"]
        # GraphQL's nodes list may itself be truncated by transport/proxy issues.
        if len(nodes) > 100 or (info["hasNextPage"] and (not nodes or not info["endCursor"])):
            raise RuntimeError(f"{repo}: malformed/truncated page (nodes={len(nodes)})")
        now = datetime.now(timezone.utc).isoformat()
        with db:
            for pr in nodes:
                db.execute("""INSERT INTO pulls(repo,number,title,body,merged,sha,kind)
                    VALUES(?,?,?,?,?,?,?) ON CONFLICT(repo,number) DO UPDATE SET
                    title=excluded.title,body=excluded.body,merged=excluded.merged,
                    sha=excluded.sha,kind=excluded.kind""",
                    (repo, pr["number"], pr.get("title"), pr.get("body"),
                     pr.get("mergedAt"), (pr.get("mergeCommit") or {}).get("oid"),
                     classify(pr.get("title") or "", pr.get("body") or "")))
            pages += 1
            scanned += len(nodes)
            cursor = info["endCursor"]
            db.execute("""INSERT INTO pull_inventory_progress
                (repo,cursor,total,pages,scanned,complete,updated) VALUES(?,?,?,?,?,?,?)
                ON CONFLICT(repo) DO UPDATE SET cursor=excluded.cursor,total=excluded.total,
                pages=excluded.pages,scanned=excluded.scanned,complete=excluded.complete,
                updated=excluded.updated""",
                (repo, cursor, total, pages, scanned, 0, now))
            db.execute("""INSERT INTO pull_inventory_pages(repo,page,end_cursor,total,nodes,recorded)
                VALUES(?,?,?,?,?,?) ON CONFLICT(repo,page) DO UPDATE SET
                end_cursor=excluded.end_cursor,total=excluded.total,nodes=excluded.nodes,
                recorded=excluded.recorded""", (repo, pages, cursor, total, len(nodes), now))
        print(f"{repo}: page {pages}, scanned {scanned}/{total}, API cost {cost_used}", flush=True)
        if not info["hasNextPage"]:
            break
        if not nodes or cursor is None:
            raise RuntimeError(f"{repo}: pagination stalled")

    stored = db.execute("SELECT COUNT(*) FROM pulls WHERE repo=?", (repo,)).fetchone()[0]
    # A single full pass can overlap a moving repository. Re-scan from the beginning
    # when totalCount changed or the stored inventory does not match the reported total.
    if stored != total or scanned != total:
        with db:
            db.execute("""UPDATE pull_inventory_progress SET cursor=NULL,pages=0,scanned=0,
                complete=0 WHERE repo=?""", (repo,))
        if cost_used >= max_points:
            raise RuntimeError(f"{repo}: coverage mismatch stored={stored}, scanned={scanned}, "
                               f"total={total}; point budget exhausted")
        print(f"{repo}: reconciling drift (stored={stored}, scanned={scanned}, total={total})",
              flush=True)
        return inventory(db, repo, max_points - cost_used)
    with db:
        db.execute("UPDATE pull_inventory_progress SET complete=1,updated=? WHERE repo=?",
                   (datetime.now(timezone.utc).isoformat(), repo))
    return {"repo": repo, "total": total, "stored": stored, "pages": pages,
            "points": cost_used, "complete": True}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repos", nargs="*", help="GitHub repositories in owner/name form")
    parser.add_argument("--list", type=Path, help="newline-delimited repository list")
    parser.add_argument("--db", type=Path, default=Path(__file__).with_name("pulls.sqlite"))
    parser.add_argument("--max-points", type=int, default=3500,
                        help="maximum GraphQL points per repository run (default: 3500)")
    args = parser.parse_args()
    repos = list(args.repos)
    if args.list:
        list_text = args.list.read_text()
        if list_text.lstrip().startswith("{"):
            repo_map = json.loads(list_text)
            if not isinstance(repo_map, dict):
                parser.error("--list JSON must be an object keyed by repository name")
            repos += list(repo_map)
        else:
            repos += [line.strip() for line in list_text.splitlines()
                      if line.strip() and not line.lstrip().startswith("#")]
    repos = list(dict.fromkeys(repos))
    if not repos:
        parser.error("provide repos or --list")
    args.db.parent.mkdir(parents=True, exist_ok=True)
    db = sqlite3.connect(args.db)
    try:
        init(db)
        results = []
        for repo in repos:  # one repository at a time keeps concurrency and point use modest
            if "/" not in repo:
                raise ValueError(f"invalid repository: {repo}")
            results.append(inventory(db, repo, args.max_points))
        print(json.dumps(results, indent=2))
    finally:
        db.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
