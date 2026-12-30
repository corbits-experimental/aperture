"""Validate a single batch before saving decisions and refreshing the catalog."""

from pathlib import Path
import concurrent.futures
import json
import sys
import tempfile
import os
import re
import fcntl
import investigate

root = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(root))
import bugs  # noqa: E402


def finish(worker):
    if not re.fullmatch("[a-z0-9-]+", worker):
        raise ValueError("Invalid worker name")
    records = json.loads((root / "reviews" / (worker + ".json")).read_text())
    db = investigate.connect()
    claimed = {
        (repo, sha)
        for repo, sha in db.execute(
            "select repo,sha from tasks where worker=? and status='investigating'",
            (worker,),
        )
    }
    if (
        not claimed
        or len(claimed) > 10
        or claimed != {(r["repo"], r["sha"]) for r in records}
    ):
        raise ValueError("Review exactly the assigned changes")
    for key in claimed:
        pairs = {
            row[0]
            for row in db.execute(
                "select original from pairs where repo=? and sha=? and status='pending'",
                key,
            )
        }
        if pairs and pairs != {
            r.get("original") for r in records if (r["repo"], r["sha"]) == key
        }:
            raise ValueError(("Include every original SHA", key))
    excerpts = []
    for record in records:
        if record["status"] != "confirmed-bug":
            continue
        slug = record["bug"]
        if not re.fullmatch(bugs.SLUG, slug):
            raise ValueError("Bad slug")
        entry = json.loads((root / "entries" / (slug + ".json")).read_text())
        for s in entry["snippets"]:
            excerpts.append((slug, entry["repo"], s["path"], s["revision"], s["code"]))
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        failures = list(filter(None, pool.map(bugs.check_source, excerpts)))
    if failures:
        raise ValueError(failures)
    with (root / "research/queue.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        with tempfile.TemporaryDirectory(dir=root) as temp:
            out = Path(temp) / "catalog"
            bugs.build(out)
            with db:
                db.execute("begin immediate")
                for record in records:
                    investigate.apply(db, record, worker)
            os.replace(out, bugs.DB)
    print(worker, len(records), "reviews,", len(excerpts), "pinned excerpts checked")


if __name__ == "__main__":
    finish(sys.argv[1])
