"""Reconcile references, agent-attribution samples and coverage against the local snapshot."""

from pathlib import Path
import json
import sqlite3

ROOT = Path(__file__).resolve().parent
db = sqlite3.connect((ROOT.parent / "bugarium.sqlite").as_uri() + "?mode=ro", uri=True)
for name in ["commits", "pulls", "candidates"]:
    db.execute(
        f"ATTACH ? AS {name}_db", ((ROOT / (name + ".sqlite")).as_uri() + "?mode=ro",)
    )
    assert db.execute(f"PRAGMA {name}_db.quick_check").fetchone() == ("ok",), name
errors = []
for repo, total, complete, scanned in db.execute(
    "SELECT p.repo,p.total,p.complete,c.scanned_prs FROM pull_inventory_progress p LEFT JOIN coverage c ON p.repo=c.repo"
):
    if not complete or total != scanned:
        errors.append((repo, "incomplete merged PR scan", total, scanned))
for repo, meta in json.loads((ROOT / "repos.json").read_text()).items():
    row = db.execute(
        "SELECT scanned_commits,scanned_prs FROM coverage WHERE repo=?", (repo,)
    ).fetchone()
    if not row or row[0] != meta["commits"] or row[1] < meta["prs"]:
        errors.append((repo, "inventory mismatch", row))
    if not db.execute("SELECT 1 FROM bugs WHERE repo=?", (repo,)).fetchone():
        print(repo, "inventoried; no curated entry yet")
    for sha, _ in meta["agent_signals"]:
        if not db.execute(
            "SELECT 1 FROM commits WHERE repo=? AND sha=?", (repo, sha)
        ).fetchone():
            errors.append((repo, "missing attribution commit", sha))
for repo, sha in (
    db.execute("""SELECT repo,ref FROM sources WHERE kind='commit'
          UNION SELECT repo,revision FROM snippets JOIN bugs ON bugs.id=snippets.bug""")
):
    if not db.execute(
        "SELECT 1 FROM commits WHERE repo=? AND sha=? UNION ALL SELECT 1 FROM pulls WHERE repo=? AND sha=? LIMIT 1",
        (repo, sha, repo, sha),
    ).fetchone():
        errors.append((repo, "commit outside inventory", sha))
for repo, number in db.execute("SELECT repo,ref FROM sources WHERE kind='pull'"):
    if not db.execute(
        "SELECT 1 FROM pulls WHERE repo=? AND number=?", (repo, int(number))
    ).fetchone():
        if (repo, number) in {
            ("nodejs/node", "26059"),
            ("nodejs/node", "5134"),
            ("portofcontext/pctx", "113"),
        }:
            print(repo, number, "external context; excluded from merged PR counts")
        else:
            errors.append((repo, "PR outside inventory", number))
for table in ["commits", "pulls", "leads", "bugs", "snippets", "evidence", "related"]:
    print(table, db.execute(f"SELECT count(*) FROM {table}").fetchone()[0])
if errors:
    raise SystemExit("\n".join(map(str, errors)))
print("Snapshot references and per-repository coverage checked.")
