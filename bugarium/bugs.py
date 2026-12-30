"""Build the local SQLite catalog from reviewed entry files."""

import argparse
import concurrent.futures
import json
import os
import re
import sqlite3
import subprocess
import tempfile
from pathlib import Path
from urllib.parse import quote

ROOT = Path(__file__).resolve().parent
DB = ROOT / "bugarium.sqlite"
SLUG = r"[a-z0-9]+(?:-[a-z0-9]+)*"
REPO = r"[\w.-]+/[\w.-]+"
SHA = r"[0-9a-f]{40}"
URL = re.compile(
    rf"https://github.com/({REPO})/(commit|pull|issues)/({SHA}|\d+)(?:#[-\w]+)?"
)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def add(db, file):
    d = json.loads(file.read_text())
    fields = "id repo title description invariant counterfactual quality reproduction".split()
    for k in fields:
        require(isinstance(d[k], str) and d[k].strip(), k)
    key = d["id"]
    require(re.fullmatch(SLUG, key) and key == file.stem, "id must match filename")
    require(re.fullmatch(REPO, d["repo"]), "repo")
    db.execute("INSERT OR IGNORE INTO repositories(repo) VALUES (?)", (d["repo"],))
    db.execute("INSERT INTO bugs VALUES(?,?,?,?,?,?,?,?)", tuple(d[k] for k in fields))
    require(any(t.startswith("mechanism:") for t in d["tags"]), "missing mechanism")
    for t in d["tags"]:
        require(re.fullmatch(rf"{SLUG}:{SLUG}", t), t)
        db.execute("INSERT INTO tags VALUES(?,?,?)", (key, *t.split(":")))
    require(d["evidence"] and d["snippets"], "include evidence and code")
    for e in d["evidence"]:
        m = URL.fullmatch(e["url"])
        require(m and e["label"].strip() and e["role"].strip(), e)
        require(re.fullmatch(SHA if m[2] == "commit" else r"\d+", m[3]), e)
        db.execute(
            "INSERT OR IGNORE INTO sources VALUES(?,?,?,?)", (e["url"], *m.groups())
        )
        db.execute(
            "INSERT INTO evidence VALUES(?,?,?,?)",
            (key, e["url"], e["role"], e["label"]),
        )
    for s in d["snippets"]:
        path = Path(s["path"])
        require(
            re.fullmatch(SHA, s["revision"])
            and s["code"].strip()
            and path.parts
            and not path.is_absolute()
            and ".." not in path.parts,
            s,
        )
        db.execute(
            "INSERT INTO snippets VALUES(?,?,?,?)",
            (key, s["path"], s["revision"], s["code"]),
        )
    return [(key, item["relation"], item["other"]) for item in d.get("related", [])]


def build(out):
    db = sqlite3.connect(out)
    try:
        db.execute("PRAGMA foreign_keys=ON")
        db.executescript((ROOT / "schema.sql").read_text())
        manifest = ROOT / "research/repos.json"
        metadata = json.loads(manifest.read_text()) if manifest.exists() else {}
        for name, r in metadata.items():
            db.execute(
                "INSERT INTO repositories VALUES(?,?,?,?,?)",
                (
                    name,
                    r["stargazerCount"],
                    r["forkCount"],
                    r["sha"],
                    json.dumps(r["agent_signals"]),
                ),
            )
        edges = []
        for file in sorted((ROOT / "entries").glob("*.json")):
            try:
                edges.extend(add(db, file))
            except Exception as err:
                raise ValueError(f"{file.name}: {err}") from err
        db.executemany("INSERT INTO related VALUES(?,?,?)", edges)
        db.execute(
            "INSERT INTO search SELECT id,repo,title,description,invariant,counterfactual,tags,reproduction,snippets,evidence FROM browser_cases"
        )
        db.commit()
        require(
            db.execute("PRAGMA integrity_check").fetchone() == ("ok",),
            "integrity check",
        )
        count, repos = db.execute(
            "SELECT count(*),count(distinct repo) FROM bugs"
        ).fetchone()
        print(f"{count} bugs in {repos} repositories")
        return count
    finally:
        db.close()


def check_source(row):
    key, repo, path, sha, code = row
    url = f"https://raw.githubusercontent.com/{repo}/{sha}/{quote(path)}"
    data = subprocess.run(
        ["curl", "--retry", "2", "--max-time", "25", "-fsS", url], capture_output=True
    )
    if data.returncode or code.strip() not in data.stdout.decode(
        "utf8", "replace"
    ).replace("\r\n", "\n"):
        return f"{key}: {url} {data.stderr.decode().strip() or 'excerpt differs'}"


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument(
        "action", choices=["build", "check", "audit", "search", "show", "tags"]
    )
    cli.add_argument("query", nargs="?", default="")
    args = cli.parse_args()
    if args.action in ("build", "check", "audit"):
        with tempfile.TemporaryDirectory(dir=ROOT) as tmp:
            out = Path(tmp) / DB.name
            count = build(out)
            if not count:
                if args.action == "audit":
                    raise SystemExit("No local entries to audit")
                if args.action == "build" and DB.exists():
                    print("No local entries; keeping the existing database.")
                    return
                print("No local entries. Add JSON files under entries/ to populate the catalog.")
            if args.action == "build":
                os.replace(out, DB)
            if args.action == "audit":
                with sqlite3.connect(out) as db:
                    rows = db.execute(
                        "SELECT bug,repo,path,revision,code FROM snippets JOIN bugs ON bug=id"
                    ).fetchall()
                    with concurrent.futures.ThreadPoolExecutor(5) as pool:
                        errors = list(filter(None, pool.map(check_source, rows)))
                    if errors:
                        raise SystemExit("\n".join(errors))
                    print(f"{len(rows)} excerpts matched pinned GitHub files")
        return
    db = sqlite3.connect(DB.as_uri() + "?mode=ro", uri=True)
    if args.action == "show":
        db.row_factory = sqlite3.Row
        row = db.execute(
            "SELECT * FROM browser_cases WHERE id=?", (args.query,)
        ).fetchone()
        if not row:
            raise SystemExit("Unknown id")
        data = dict(row)
        for k in ["snippets", "evidence"]:
            data[k] = json.loads(data[k])
        data["tags"] = data["tags"].split()
        data["related"] = [
            dict(r)
            for r in db.execute(
                "SELECT relation,other FROM related WHERE bug=?", (args.query,)
            )
        ]
        print(json.dumps(data, indent=2, ensure_ascii=False))
    elif args.action == "tags":
        for d, v, n in db.execute(
            "SELECT dimension,value,count(*) FROM tags GROUP BY 1,2 ORDER BY 1,3 DESC,2"
        ):
            print(f"{n:4} {d}:{v}")
    else:
        q = " AND ".join(
            '"' + term.replace('"', '""') + '"' for term in args.query.split()
        )
        rows = (
            db.execute(
                "SELECT id,repo,title FROM search WHERE search MATCH ? ORDER BY rank",
                (q,),
            )
            if q
            else db.execute("SELECT id,repo,title FROM bugs ORDER BY repo")
        )
        for row in rows:
            print(*row, sep="\t")


if __name__ == "__main__":
    main()
