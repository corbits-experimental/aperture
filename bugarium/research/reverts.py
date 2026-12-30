"""Resolve explicit revert messages against pinned history. No inference from title similarity."""

import csv
from datetime import datetime
from pathlib import Path
import re
import sqlite3

ROOT = Path(__file__).resolve().parent
db = sqlite3.connect((ROOT / "commits.sqlite").as_uri() + "?mode=ro", uri=True)
rows = []
for repo, sha, subject, body, day in db.execute(
    "SELECT repo,sha,subject,body,committed FROM commits WHERE body LIKE '%this reverts commit%'"
):
    for ref in set(re.findall(r"(?im)^this reverts commit ([a-f0-9]{7,40})\b", body)):
        matches = db.execute(
            "SELECT sha,subject,committed FROM commits WHERE repo=? AND sha GLOB ?",
            (repo, ref.lower() + "*"),
        ).fetchall()
        if len(matches) != 1:
            continue
        original, title, created = matches[0]
        hours = (
            datetime.fromisoformat(day) - datetime.fromisoformat(created)
        ).total_seconds() / 3600
        base = "https://github.com/" + repo + "/commit/"
        rows.append(
            (repo, base + original, base + sha, round(hours, 2), title, subject)
        )
with (ROOT / "reverts.csv").open("w") as out:
    writer = csv.writer(out)
    writer.writerow(
        [
            "repo",
            "original",
            "revert",
            "elapsed_hours",
            "original_title",
            "revert_title",
        ]
    )
    writer.writerows(sorted(rows))
print(
    len(rows),
    "explicit, uniquely resolved revert pairs in",
    len(set(r[0] for r in rows)),
    "repos",
)
print(sum(0 <= r[3] <= 24 for r in rows), "within 24 hours by committer timestamp")
