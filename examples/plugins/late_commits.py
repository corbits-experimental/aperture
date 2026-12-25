"""Example plugin: a risk signal, made from a program.

    [[plugin]]
    name = "late"
    command = ["python3", "examples/plugins/late_commits.py"]

    [[signal]]
    id = "late"
    of = "change"
    analysis = "late-commits"
    weight = 0.5

It gives every commit a number. Aperture compares the number of the change
under review, called `change`, with those of earlier commits.
"""

import json
import sys
import time

MANIFEST = {
    "id": "late-commits",
    "question": "Which commits were made late in the day (UTC)?",
    "reads": ["commits"],
    "params": [
        {"name": "from", "help": "revision to compare with", "default": ""},
        {"name": "to", "help": "revision", "default": ""},
        {"name": "commits", "help": "how far back", "default": 1000},
    ],
}


def report(commits):
    hour = lambda c: time.gmtime(c["time"] or time.time()).tm_hour
    return {"title": "Late commits", "shape": "ranking", "metric": "hour", "items": [{"label": c["id"], "value": hour(c), "at": {"path": ""}} for c in commits]}


request = json.load(sys.stdin)
json.dump({"manifest": MANIFEST} if request["op"] == "manifest" else {"report": report(request["data"]["commits"])}, sys.stdout)
