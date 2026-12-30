"""Rank every public commit and merged PR by textual evidence, preserving both records."""

import argparse
import csv
import json
import re
import sqlite3
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parent
RULES = {
    "regression": r"\b(?:regress(?:ed|ions?|es)?|broke[n]? (?:by|since|after|in)|introduced (?:by|in)|used to work|stopped working)\b",
    "fix": r"\b(?:fix(?:e[sd])?|bugfix|repair(?:s|ed)?|resolve[sd]?|prevent[sed]*|restore[sd]?|avoid[sed]*|correct(?:s|ed)?)\b",
    "churn": r"\b(?:revert(?:s|ed|ing)?|rollback|roll back|back out|reapply|redo|rel[a-]?nd|follow[- ]?up|reintroduc(?:es?|ed)|re[- ]?fix|rework(?:ed)?|undo)\b",
    "failure": r"\b(?:panic|crash|hang|deadlock|leak|race|corrupt|truncate|stall|duplicate|stale|disappear|drop|lost|loss|incorrect|wrong|timeout|flaky|orphan|broken|fail|missing)\w*\b",
    "test": r"\b(?:regression test|reproducer|reproduction|repro steps|fails? before|red before|before (?:the )?fix|fails? on (?:main|master|dev)|passes? after)\b",
    "predecessor": r"\b(?:regress\w*|broke\w*|introduced|revert\w*|follow[- ]?up|caused by|since)\b[^\n]{0,95}?(?:#\d+|/pull/\d+|\b[0-9a-f]{7,40}\b)",
}
PATTERNS = {k: re.compile(p, re.I) for k, p in RULES.items()}


def classify(title, body):
    # Remove unchecked checklist items, common in PR templates.
    text = title + "\n" + re.sub(r"(?m)^\s*[-*] \[ \].*$", "", body or "")
    signals = {k: m[0] for k, p in PATTERNS.items() if (m := p.search(text))}
    score = sum(w for k, w in zip(RULES, [5, 2, 3, 2, 3, 6]) if k in signals)
    if PATTERNS["fix"].search(title):
        score += 2
    if PATTERNS["regression"].search(title):
        score += 3
    return [int(k in signals) for k in RULES] + [
        score,
        json.dumps(signals, ensure_ascii=False),
    ]


def process():
    catalog = json.loads((ROOT / "repos.json").read_text())
    out = ROOT / "candidates.sqlite"
    tmp = out.with_suffix(".tmp")
    if tmp.exists():
        tmp.unlink()
    db = sqlite3.connect(tmp)
    db.executescript("""
      CREATE TABLE leads(repo,kind,ref,sha,day,title,regression,fix,churn,failure,test,predecessor,score,signals,
                         PRIMARY KEY(repo,kind,ref));
      CREATE TABLE coverage(repo PRIMARY KEY,stars,forks,planned_commits,scanned_commits,
                            planned_prs,scanned_prs,regression,fix,churn,linked);
    """)
    for name, sql in [
        ("commits", "SELECT repo,sha,sha,committed,subject,body FROM commits"),
        ("pulls", "SELECT repo,number,sha,merged,title,body FROM pulls"),
    ]:
        conn = sqlite3.connect(
            (ROOT / (name + ".sqlite")).as_uri() + "?mode=ro", uri=True
        )

        def rows():
            for repo, ref, sha, date, title, body in conn.execute(sql):
                if repo in catalog:
                    yield (
                        repo,
                        "pr" if name == "pulls" else "commit",
                        str(ref),
                        sha,
                        date[:10],
                        title,
                        *classify(title, body),
                    )

        db.executemany("INSERT INTO leads VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)", rows())
        conn.close()
    db.execute("CREATE INDEX by_score ON leads(repo,score DESC)")
    for repo, r in catalog.items():
        c, p, reg, fix, churn, linked = db.execute(
            """SELECT count(*) filter(where kind='commit'),
            count(*) filter(where kind='pr'),sum(regression),sum(fix),sum(churn),sum(predecessor)
            FROM leads WHERE repo=?""",
            (repo,),
        ).fetchone()
        db.execute(
            "INSERT INTO coverage VALUES(?,?,?,?,?,?,?,?,?,?,?)",
            (
                repo,
                r["stargazerCount"],
                r["forkCount"],
                r["commits"],
                c,
                r["prs"],
                p,
                reg,
                fix,
                churn,
                linked,
            ),
        )
    db.commit()
    with (ROOT / "coverage.csv").open("w") as file:
        w = csv.writer(file)
        q = db.execute("SELECT * FROM coverage ORDER BY repo")
        w.writerow([col[0] for col in q.description])
        w.writerows(q)
    print(
        "commit, PR, regression, fix, churn, predecessor mentions:",
        db.execute(
            "SELECT sum(scanned_commits),sum(scanned_prs),sum(regression),sum(fix),sum(churn),sum(linked) FROM coverage"
        ).fetchone(),
    )
    print(
        "inventory differences:",
        db.execute(
            "SELECT repo,scanned_commits-planned_commits,scanned_prs-planned_prs FROM coverage WHERE scanned_commits!=planned_commits OR scanned_prs!=planned_prs"
        ).fetchall(),
    )
    db.close()
    os.replace(tmp, out)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--scan", action="store_true")
    cli.add_argument("--repo", default="")
    cli.add_argument("--signal", choices=RULES)
    cli.add_argument("--limit", type=int, default=12)
    cli.add_argument("--kind", choices=["pr", "commit"])
    args = cli.parse_args()
    if args.scan:
        process()
    db = sqlite3.connect((ROOT / "candidates.sqlite").as_uri() + "?mode=ro", uri=True)
    where = "score>0 AND repo LIKE ?"
    params = ["%" + args.repo + "%"]
    if args.signal:
        where += " AND " + args.signal
    if args.kind:
        where += " AND kind=?"
        params.append(args.kind)
    for repo, kind, ref, day, title, signals in db.execute(
        f"""
        SELECT repo,kind,ref,day,title,signals FROM (
            SELECT *,row_number() OVER(PARTITION BY repo,coalesce(nullif(sha,''),ref)
              ORDER BY score DESC,kind DESC) rn FROM leads WHERE {where}
        ) WHERE rn=1 ORDER BY score DESC,day DESC,repo,ref LIMIT ?""",
        params + [args.limit],
    ):
        print(
            day,
            title[:110],
            f"https://github.com/{repo}/{'pull' if kind == 'pr' else 'commit'}/{ref}",
            json.loads(signals).get("predecessor", ""),
            sep="  ",
        )


if __name__ == "__main__":
    main()
