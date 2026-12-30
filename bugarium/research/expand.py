"""Collect a vetted expansion manifest; promote only inventories matching their source totals."""

import concurrent.futures
import contextlib
import json
import sqlite3
import sys
from pathlib import Path
import git_history
import pr_history

root = Path(__file__).resolve().parent
manifest = root / "repos.json"
existing = json.loads(manifest.read_text())
extra = json.loads((root / "expansion.json").read_text())


def fetch(repo):
    meta = extra[repo]
    with contextlib.closing(sqlite3.connect(root / f"{mode}.sqlite", timeout=90)) as db:
        if mode == "pulls":
            if db.execute(
                "select 1 from pull_inventory_progress where repo=? and complete=1",
                (repo,),
            ).fetchone():
                return
            pr_history.inventory(db, repo, 1000)
        else:
            if db.execute(
                "select 1 from repo_provenance where repo=? and actual_head=? and actual_count=?",
                (repo, meta["sha"], meta["commits"]),
            ).fetchone():
                return
            git_history.inventory(
                dict(repo=repo, planned_count=meta["commits"], **meta), db
            )


if __name__ == "__main__":
    mode = sys.argv[1]
    if mode == "promote":
        c = sqlite3.connect(root / "commits.sqlite")
        c.execute("attach ? as p", (str(root / "pulls.sqlite"),))
        for repo, m in extra.items():
            assert c.execute(
                "select actual_head,actual_count from repo_provenance where repo=?",
                (repo,),
            ).fetchone() == (m["sha"], m["commits"]), repo
            assert c.execute(
                "select complete=1 and total=(select count(*) from pulls where repo=?) from pull_inventory_progress where repo=?",
                (repo, repo),
            ).fetchone() == (1,), repo
        manifest.write_text(json.dumps(existing | extra, indent=1) + "\n")
    elif mode in ("pulls", "commits"):
        with concurrent.futures.ThreadPoolExecutor(5 if mode == "pulls" else 3) as pool:
            list(pool.map(fetch, sorted(extra, key=lambda n: -extra[n]["prs"])))
    else:
        raise SystemExit("choose commits, pulls or promote")
