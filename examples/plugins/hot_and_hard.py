"""Example plugin: a report made from what Aperture already knows.

It asks one question in the query language and runs one analysis, then joins
the two: functions that are hard to follow, in files where bugs are likely.

    [[plugin]]
    name = "hot-and-hard"
    command = ["python3", "examples/plugins/hot_and_hard.py"]

`needs` may name any analysis that `aperture analyze` lists, other plugins
too. "$above" and "${above}" stand for this plugin's own parameter.
"""

import json
import sys

MANIFEST = {
    "id": "hot-and-hard",
    "question": "Which functions are hard to follow and in files where bugs are likely?",
    "params": [{"name": "above", "help": "cognitive complexity", "default": 15}],
    "needs": {
        "hard": {"analysis": "ask", "params": {"query": "find functions f where f.cognitive > ${above} and not f.is_test show f, f.file, f.cognitive", "limit": 10000}},
        "risk": {"analysis": "risk", "params": {"limit": 10000}},
    },
}


def report(data):
    risk = {i["label"]: i["value"] for i in data["risk"]["items"]}
    c = {name: n for n, name in enumerate(data["hard"]["columns"])}
    items = []
    for row in data["hard"]["rows"]:
        # A function is written as `Type.method src/a.rs:12`.
        name, _, at = row[c["f"]].rpartition(" ")
        path, _, line = at.rpartition(":")
        items.append({"label": name, "value": round(risk.get(path, 0) * row[c["f.cognitive"]], 1), "at": {"path": path, "line": int(line)}, "extra": {}})
    items.sort(key=lambda i: -i["value"])
    return {"title": "Hard to follow, in risky files", "shape": "ranking", "metric": "cognitive complexity × risk", "items": items, "omitted": 0, "notes": data["hard"].get("notes", [])}


request = json.load(sys.stdin)
json.dump({"manifest": MANIFEST} if request["op"] == "manifest" else {"report": report(request["data"])}, sys.stdout)
