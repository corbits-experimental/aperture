"""Example plugin: our own `untested-changes`, written as a project would.

It joins what a change touched, which it reads, with a question in the query
language. A test compares it with the built-in report, so that a plugin can
always do what one of ours does.

    [[plugin]]
    name = "changed-without-test"
    command = ["python3", "examples/plugins/untested_changes.py"]
"""

import json
import sys

MANIFEST = {
    "id": "changed-without-test",
    "question": "Which changed functions does no test reach?",
    "reads": ["change"],
    "needs": {"alone": {"analysis": "ask", "params": {"query": "find functions f where not f.is_test and not tests calls+ f show f", "limit": 1000000}}},
    "params": [
        {"name": "from", "help": "revision to compare with", "default": ""},
        {"name": "to", "help": "revision", "default": ""},
    ],
}


def report(data):
    # A function is written as `Type.method src/a.rs:12`.
    # What a guessed use may reach is marked `possibly`, and is left out.
    sure = data["alone"]["columns"].index("certain") if "certain" in data["alone"]["columns"] else None
    alone = {row[0].rpartition(" ")[2] for row in data["alone"]["rows"] if sure is None or row[sure] == "yes"}
    items = [
        {"rule": "untested-change", "severity": "note", "message": f"{s['name']} was {s['change']} and no test is seen to reach it", "at": {"path": s["path"], "line": s["line"]}, "fingerprint": s["path"] + s["name"]}
        for s in data["change"]["symbols"]
        if s["change"] in ("added", "modified", "signature") and f"{s['path']}:{s.get('line')}" in alone
    ]
    return {"title": "Changed without a test", "shape": "findings", "items": items}


request = json.load(sys.stdin)
json.dump({"manifest": MANIFEST} if request["op"] == "manifest" else {"report": report(request["data"])}, sys.stdout)
