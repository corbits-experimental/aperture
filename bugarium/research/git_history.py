#!/usr/bin/env python3
"""Inventory commit metadata from pinned GitHub branch tips without checkout."""

from __future__ import annotations

import argparse
import json
import re
import sqlite3
import subprocess
import sys
import tempfile
from pathlib import Path


DEFAULT_DB = Path(__file__).with_name("commits.sqlite")
TMP_ROOT = Path(tempfile.gettempdir()) / "opencode"


def git(*args: str, cwd: Path | None = None) -> str:
    result = subprocess.run(
        ["git", *args],
        cwd=cwd,
        check=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    return result.stdout.strip()


def classify(subject: str, body: str) -> str:
    text = f"{subject}\n{body}".lower()
    if re.search(r"\b(regress(?:ion|ed|es)?|regression)\b", text):
        return "regression"
    if re.search(r"\b(fix(?:es|ed)?|bugfix|hotfix|patch(?:es|ed)?)\b", text):
        return "fix"
    if re.search(r"\b(churn|refactor|reformat|rename|cleanup|clean up|generated)\b", text):
        return "churn"
    return "other"


def init_db(db: sqlite3.Connection) -> None:
    db.execute(
        """CREATE TABLE IF NOT EXISTS commits (
            repo TEXT NOT NULL,
            sha TEXT NOT NULL,
            subject TEXT NOT NULL,
            body TEXT NOT NULL,
            committed TEXT NOT NULL,
            parents TEXT NOT NULL,
            kind TEXT NOT NULL,
            PRIMARY KEY (repo, sha)
        )"""
    )
    db.execute(
        """CREATE TABLE IF NOT EXISTS repo_provenance (
            repo TEXT PRIMARY KEY,
            planned_sha TEXT,
            actual_head TEXT NOT NULL,
            planned_count INTEGER,
            actual_count INTEGER NOT NULL,
            branch TEXT NOT NULL,
            source TEXT NOT NULL
        )"""
    )


def read_manifest(path: Path) -> list[dict]:
    text = path.read_text()
    if path.suffix.lower() == ".json":
        data = json.loads(text)
        if not isinstance(data, dict):
            raise ValueError(f"{path}: expected an object keyed by repo name")
        rows = []
        for repo, value in data.items():
            if not isinstance(value, dict):
                raise ValueError(f"{path}: {repo}: expected an object")
            rows.append(
                {
                    "repo": repo,
                    **value,
                    "planned_count": value.get("commits"),
                }
            )
        return rows
    rows = []
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        try:
            item = json.loads(line)
        except json.JSONDecodeError as exc:
            raise ValueError(f"{path}:{n}: expected JSON object per line") from exc
        if "repo" not in item:
            raise ValueError(f"{path}:{n}: missing repo")
        rows.append(item)
    return rows


def resolve_default(repo: str) -> tuple[str, str]:
    url = f"https://github.com/{repo}.git"
    output = git("ls-remote", "--symref", url, "HEAD")
    branch = ""
    head = ""
    for line in output.splitlines():
        fields = line.split()
        if len(fields) >= 3 and fields[0] == "ref:" and fields[2] == "HEAD":
            branch = fields[1].removeprefix("refs/heads/")
        elif len(fields) >= 2 and fields[1] == "HEAD":
            head = fields[0]
    if not branch or not head:
        raise RuntimeError(f"Could not resolve default branch and HEAD for {repo}")
    return branch, head


def inventory(item: dict, db: sqlite3.Connection) -> None:
    repo = item["repo"].strip("/")
    if repo.count("/") != 1:
        raise ValueError(f"repo must be owner/name: {repo}")
    default_branch, discovered_sha = resolve_default(repo)
    branch = item.get("branch") or default_branch
    planned_sha = item.get("sha") or discovered_sha
    planned_count = item.get("planned_count")
    url = f"https://github.com/{repo}.git"
    TMP_ROOT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="git-history-", dir=TMP_ROOT) as tmp:
        bare = Path(tmp) / "repo.git"
        git(
            "clone",
            "--filter=tree:0",
            "--bare",
            "--single-branch",
            "--no-tags",
            "--branch",
            branch,
            url,
            str(bare),
        )
        actual_head = git("rev-parse", "HEAD", cwd=bare)
        if actual_head != planned_sha:
            # Fetch the requested pin explicitly if the default branch moved
            # between discovery and clone, or if the manifest pins an older tip.
            git(
                "fetch",
                "--filter=tree:0",
                "origin",
                planned_sha,
                cwd=bare,
            )
            actual_head = git("rev-parse", "FETCH_HEAD", cwd=bare)
        if actual_head != planned_sha:
            raise RuntimeError(
                f"{repo}: requested pin {planned_sha}, fetched {actual_head}"
            )
        raw = subprocess.run(
            [
                "git",
                "log",
                "--format=%H%x00%T%x00%P%x00%cI%x00%s%x00%b%x00%x1e",
                "--no-show-signature",
                actual_head,
            ],
            cwd=bare,
            check=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        ).stdout
        commits = []
        for record in raw.split(b"\x1e"):
            if not record.strip(b"\n"):
                continue
            fields = record.strip(b"\n").split(b"\x00")
            if len(fields) < 6:
                continue
            sha, _tree, parents, committed, subject, body = fields[:6]
            subject_text = subject.decode("utf-8", "replace")
            body_text = body.decode("utf-8", "replace").strip()
            commits.append(
                (
                    repo,
                    sha.decode(),
                    subject_text,
                    body_text,
                    committed.decode(),
                    parents.decode(),
                    classify(subject_text, body_text),
                )
            )
    with db:
        db.executemany(
            """INSERT INTO commits(repo,sha,subject,body,committed,parents,kind)
               VALUES(?,?,?,?,?,?,?)
               ON CONFLICT(repo,sha) DO UPDATE SET
                 subject=excluded.subject, body=excluded.body,
                 committed=excluded.committed, parents=excluded.parents,
                 kind=excluded.kind""",
            commits,
        )
        db.execute(
            """INSERT INTO repo_provenance
               (repo,planned_sha,actual_head,planned_count,actual_count,branch,source)
               VALUES(?,?,?,?,?,?,?)
               ON CONFLICT(repo) DO UPDATE SET
                 planned_sha=excluded.planned_sha,
                 actual_head=excluded.actual_head,
                 planned_count=excluded.planned_count,
                 actual_count=excluded.actual_count,
                 branch=excluded.branch, source=excluded.source""",
            (
                repo,
                planned_sha,
                actual_head,
                planned_count,
                len(commits),
                branch,
                url,
            ),
        )
    print(
        f"{repo}: branch={branch} head={actual_head} "
        f"planned_count={planned_count if planned_count is not None else 'unknown'} "
        f"actual_count={len(commits)}"
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", help="GitHub owner/name; resolves current default branch")
    parser.add_argument("--sha", help="Exact pinned SHA (requires --repo)")
    parser.add_argument("--planned-count", type=int)
    parser.add_argument("--manifest", type=Path, help="JSON object keyed by repo, or JSONL")
    parser.add_argument("--db", type=Path, default=DEFAULT_DB)
    args = parser.parse_args()
    if bool(args.repo) == bool(args.manifest):
        parser.error("provide exactly one of --repo or --manifest")
    if args.sha and not args.repo:
        parser.error("--sha requires --repo")
    items = (
        [{"repo": args.repo, **({"sha": args.sha} if args.sha else {}),
          **({"planned_count": args.planned_count} if args.planned_count is not None else {})}]
        if args.repo
        else read_manifest(args.manifest)
    )
    args.db.parent.mkdir(parents=True, exist_ok=True)
    with sqlite3.connect(args.db) as db:
        init_db(db)
    failures = 0
    for item in items:
        try:
            with sqlite3.connect(args.db) as db:
                inventory(item, db)
        except Exception as exc:
            failures += 1
            print(f"{item.get('repo', '<unknown>')}: ERROR: {exc}", file=sys.stderr)
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
