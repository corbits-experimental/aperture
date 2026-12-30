"""Durable review queue. Record one disposition per change, retaining all source records."""

import argparse
import csv
import json
import re
import sqlite3
from pathlib import Path

ROOT = Path(__file__).resolve().parent
REVIEWS = ROOT.parent / "reviews"
TIERS = ("revert", "predecessor", "regression", "churn", "fix", "other-signal")
FINAL = (
    "confirmed-bug",
    "duplicate",
    "intentional-change",
    "non-behavioral",
    "insufficient-evidence",
)
SCHEMA = """
CREATE TABLE IF NOT EXISTS tasks(
 repo TEXT NOT NULL, sha TEXT NOT NULL, tier INTEGER NOT NULL, score INTEGER NOT NULL,
 title TEXT NOT NULL, day TEXT, original TEXT,
 status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','investigating','confirmed-bug',
 'duplicate','intentional-change','non-behavioral','insufficient-evidence')),
 worker TEXT, expires INTEGER, reason TEXT, sources TEXT, bug TEXT,
 PRIMARY KEY(repo,sha));
CREATE INDEX IF NOT EXISTS priority ON tasks(status,tier,score DESC);
CREATE TABLE IF NOT EXISTS history(
 id INTEGER PRIMARY KEY, repo TEXT, sha TEXT, event TEXT, worker TEXT, reason TEXT,
 sources TEXT, bug TEXT, recorded TEXT DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS refs(repo TEXT, sha TEXT, kind TEXT, ref TEXT,
 PRIMARY KEY(repo,kind,ref));
CREATE INDEX IF NOT EXISTS changes ON refs(repo,sha);
CREATE TABLE IF NOT EXISTS pairs(repo TEXT,sha TEXT,original TEXT,position INTEGER,
 status TEXT DEFAULT 'pending', reason TEXT, sources TEXT, bug TEXT, worker TEXT,
 PRIMARY KEY(repo,sha,original));
"""


def connect(path=ROOT / "queue.sqlite"):
    db = sqlite3.connect(path, timeout=30)
    db.row_factory = sqlite3.Row
    db.execute("pragma journal_mode=wal")
    db.executescript(SCHEMA)
    return db


def sync(db, link=True):
    db.execute("attach ? as inventory", (str(ROOT / "candidates.sqlite"),))
    db.execute("attach ? as catalog", (str(ROOT.parent / "bugarium.sqlite"),))
    db.execute("begin immediate")
    # The marker pr:N is unique even when GitHub no longer exposes the merge commit.
    db.execute("""INSERT INTO tasks(repo,sha,tier,score,title,day)
        SELECT repo,coalesce(nullif(sha,''),'pr:'||ref),
        min(case when predecessor then 1 when regression then 2 when churn then 3 when fix then 4 else 5 end),
        max(score),title,day FROM inventory.leads
        GROUP BY 1,2 HAVING max(score)>0
        ON CONFLICT(repo,sha) DO UPDATE SET tier=min(tasks.tier,excluded.tier),
        score=excluded.score,title=excluded.title,day=excluded.day""")
    with (ROOT / "reverts.csv").open() as file:
        for index, row in enumerate(csv.DictReader(file)):
            db.execute(
                "insert or ignore into pairs(repo,sha,original,position) values(?,?,?,?)",
                (
                    row["repo"],
                    row["revert"].split("/")[-1],
                    row["original"].split("/")[-1],
                    index,
                ),
            )
            db.execute(
                """insert into tasks(repo,sha,tier,score,title,original) values(?,?,0,0,?,?)
             on conflict(repo,sha) do update set tier=0,original=excluded.original""",
                (
                    row["repo"],
                    row["revert"].split("/")[-1],
                    row["revert_title"],
                    row["original"].split("/")[-1],
                ),
            )
    db.execute("""insert or replace into refs select l.repo,t.sha,l.kind,l.ref from inventory.leads l
              join tasks t on t.repo=l.repo and t.sha=coalesce(nullif(l.sha,''),'pr:'||l.ref)""")
    if not link:
        db.commit()
        return
    # Existing catalog records count only for explicitly linked repairs. Never close
    # a revert just because its original edit appears in an unrelated bug.
    for r in db.execute("""select t.repo,t.sha,e.bug,json_group_array(s.url) urls,b.description from catalog.evidence e
      join catalog.sources s using(url) join catalog.bugs b on b.id=e.bug
      join refs r on r.repo=s.repo and r.ref=s.ref and r.kind=case s.kind when 'pull' then 'pr' else s.kind end
      join tasks t on r.repo=t.repo and r.sha=t.sha
      where e.role='fixed-by' and t.status='pending' and t.tier>0 group by t.repo,t.sha
      having count(distinct e.bug)=1""").fetchall():
        apply(
            db,
            dict(
                repo=r["repo"],
                sha=r["sha"],
                status="confirmed-bug",
                reason=r["description"],
                sources=json.loads(r["urls"]),
                bug=r["bug"],
            ),
            "catalog",
        )
    db.commit()


def apply(db, item, worker):
    repo, sha, status, reason, sources = [
        item[k] for k in ("repo", "sha", "status", "reason", "sources")
    ]
    bug = item.get("bug")
    key = (repo, sha)
    old = db.execute("select * from tasks where repo=? and sha=?", key).fetchone()
    if (
        not old
        or status not in (*FINAL, "pending")
        or not isinstance(reason, str)
        or len(reason.strip()) < 15
    ):
        raise ValueError((key, "unknown change, invalid status or missing reason"))
    if (
        not isinstance(sources, list)
        or (not sources and status != "pending")
        or any(
            not re.fullmatch(
                r"https://github\.com/[\w.-]+/[\w.-]+/(?:pull|issues|commit|blob|compare)/\S+",
                u,
            )
            for u in sources
        )
    ):
        raise ValueError((key, "invalid GitHub sources", sources))
    if status == "confirmed-bug" and not bug:
        raise ValueError((key, "confirmed bug needs catalog id"))
    if bug:
        if not re.fullmatch(r"[a-z0-9-]+", bug):
            raise ValueError((key, "invalid slug"))
        entry = json.loads((ROOT.parent / "entries" / (bug + ".json")).read_text())
        if entry["id"] != bug or (status == "confirmed-bug" and entry["repo"] != repo):
            raise ValueError((key, "wrong bug", bug))
    encoded = json.dumps(sources)
    if old["tier"] == 0:
        original = item.get("original")
        pairs = db.execute("select * from pairs where repo=? and sha=?", key).fetchall()
        if not original:
            matches = [
                p["original"]
                for p in pairs
                if f"https://github.com/{repo}/commit/{p['original']}" in sources
            ]
            if len(matches) == 1:
                original = matches[0]
        if not original and len(pairs) == 1:
            original = pairs[0]["original"]
        pair = next((p for p in pairs if p["original"] == original), None)
        if not pair:
            raise ValueError((key, "specify original SHA for multi-revert"))
        if (pair["status"], pair["reason"], pair["bug"], pair["sources"]) == (
            status,
            reason,
            bug,
            encoded,
        ):
            return
        if pair["status"] in FINAL or (
            old["status"] == "investigating" and old["worker"] != worker
        ):
            raise ValueError((key, "pair already reviewed or claimed"))
        db.execute(
            "update pairs set status=?,reason=?,sources=?,bug=?,worker=? where repo=? and sha=? and original=?",
            (status, reason, encoded, bug, worker, *key, original),
        )
        db.execute(
            "insert into history(repo,sha,event,worker,reason,sources,bug) values(?,?,?,?,?,?,?)",
            (*key, status, worker, original + ": " + reason, encoded, bug),
        )
        pairs = db.execute("select * from pairs where repo=? and sha=?", key).fetchall()
        if len(pairs) > 1:
            if any(p["status"] == "pending" for p in pairs):
                return
            chosen = min(pairs, key=lambda p: FINAL.index(p["status"]))
            status, reason, bug, encoded = [
                chosen[k] for k in ("status", "reason", "bug", "sources")
            ]
        db.execute(
            "update tasks set status=?,worker=?,expires=null,reason=?,sources=?,bug=? where repo=? and sha=?",
            (status, worker, reason, encoded, bug, *key),
        )
        return
    if (
        old["status"] == status
        and old["reason"] == reason
        and old["sources"] == encoded
        and old["bug"] == bug
    ):
        return
    if old["status"] in FINAL or (
        old["status"] == "investigating" and old["worker"] != worker
    ):
        raise ValueError((key, "already reviewed or owned by", old["worker"]))
    db.execute(
        "update tasks set status=?,worker=?,expires=null,reason=?,sources=?,bug=? where repo=? and sha=?",
        (status, worker, reason, encoded, bug, *key),
    )
    db.execute(
        "insert into history(repo,sha,event,worker,reason,sources,bug) values (?,?,?,?,?,?,?)",
        (*key, status, worker, reason, encoded, bug),
    )


def claim(db, worker, limit, tier=None, repo=None):
    if not 0 < limit <= 100 or not worker:
        raise ValueError("claim 1–100 changes with a unique worker name")
    db.execute("begin immediate")
    db.execute(
        "update tasks set status='pending',worker=null,expires=null where status='investigating' and expires<=unixepoch()"
    )
    sql = "select * from tasks where status='pending'"
    args = []
    if tier is not None:
        sql += " and tier=?"
        args.append(TIERS.index(tier))
    if repo:
        sql += " and repo=?"
        args.append(repo)
    rows = db.execute(
        sql + " order by tier,score desc,day desc,repo,sha limit ?", (*args, limit)
    ).fetchall()
    batch = []
    for row in rows:
        key = row["repo"], row["sha"]
        db.execute(
            "update tasks set status='investigating',worker=?,expires=unixepoch()+7200 where repo=? and sha=?",
            (worker, *key),
        )
        db.execute(
            "insert into history(repo,sha,event,worker) values(?,?,'investigating',?)",
            (*key, worker),
        )
        task = {k: row[k] for k in ("repo", "sha", "title", "original", "day")}
        task["tier"] = TIERS[row["tier"]]
        task["originals"] = [
            r[0]
            for r in db.execute(
                "select original from pairs where repo=? and sha=? and status='pending'",
                key,
            )
        ]
        task["sources"] = [
            f"https://github.com/{key[0]}/{'pull' if kind == 'pr' else 'commit'}/{ref}"
            for kind, ref in db.execute(
                "select kind,ref from refs where repo=? and sha=?", key
            )
        ]
        batch.append(task)
    db.commit()
    return batch


def report(db):
    statuses = ("pending", "investigating", *FINAL)
    print("tier", *statuses, "total", sep="\t")
    for idx, name in enumerate(TIERS):
        counts = dict(
            db.execute(
                "select status,count(*) from tasks where tier=? group by status", (idx,)
            )
        )
        print(
            name, *(counts.get(s, 0) for s in statuses), sum(counts.values()), sep="\t"
        )
    print("Distinct changes:", db.execute("select count(*) from tasks").fetchone()[0])
    print(
        "Revert pairs:",
        dict(db.execute("select status,count(*) from pairs group by status")),
    )


def main():
    p = argparse.ArgumentParser()
    p.add_argument(
        "action",
        choices=["sync", "index", "claim", "import", "status", "export", "reopen"],
    )
    p.add_argument("files", nargs="*", type=Path)
    p.add_argument("--tier", choices=TIERS)
    p.add_argument("--worker")
    p.add_argument("--repo")
    p.add_argument("--sha")
    p.add_argument("--reason")
    p.add_argument("--limit", type=int, default=10)
    a = p.parse_args()
    db = connect()
    if a.action in ("sync", "index"):
        sync(db, a.action == "sync")
    if a.action == "claim":
        print(json.dumps(claim(db, a.worker, a.limit, a.tier, a.repo), indent=2))
        return
    if a.action == "import":
        for f in a.files or sorted(REVIEWS.glob("*.json")):
            with db:
                db.execute("begin immediate")
                for item in json.loads(f.read_text()):
                    apply(db, item, a.worker or f.stem)
    if a.action == "reopen":
        if not all((a.worker, a.repo, a.sha, a.reason)):
            p.error("reopen requires --worker --repo --sha --reason")
        with db:
            result = db.execute(
                "update tasks set status='pending',worker=null,expires=null,bug=null,reason=null,sources=null where repo=? and sha=?",
                (a.repo, a.sha),
            )
            if not result.rowcount:
                raise ValueError("unknown change")
            db.execute(
                "insert into history(repo,sha,event,worker,reason) values(?,?,'reopened',?,?)",
                (a.repo, a.sha, a.worker, a.reason),
            )
            db.execute(
                "update pairs set status='pending',worker=null,bug=null,reason=null,sources=null where repo=? and sha=?",
                (a.repo, a.sha),
            )
    if a.action == "export":
        with (ROOT / "dispositions.csv").open("w") as f:
            w = csv.writer(f)
            cursor = db.execute("""select repo,sha,original,status,worker,reason,sources,bug from tasks where tier>0 and (status!='pending' or reason is not null)
                union all select repo,sha,original,status,worker,reason,sources,bug from pairs where status!='pending' or reason is not null order by repo,sha""")
            w.writerow([c[0] for c in cursor.description])
            w.writerows(cursor)
    report(db)


if __name__ == "__main__":
    main()
