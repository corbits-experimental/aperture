"""Example plugin: a check that takes part in every review.

    [[plugin]]
    name = "risky-words"
    command = ["python3", "examples/plugins/risky_words.py"]

`part_of` puts it into `problems`, and so into `aperture review`; the review
does not know it. `aperture.toml` can turn it off again:

    [compose.problems]
    off = ["risky-words"]
"""

import json
import sys

MANIFEST = {
    "id": "risky-words",
    "question": "Did this change touch code about money or access?",
    "part_of": ["problems"],
    "reads": ["change"],
    "params": [
        {"name": "from", "help": "revision to compare with", "default": ""},
        {"name": "to", "help": "revision", "default": ""},
        {"name": "words", "help": "separated by commas", "default": "pay,price,password,token,permission"},
    ],
}


def report(params, data):
    words = params["words"].split(",")
    items = [
        {"rule": "risky-words", "severity": "warning", "message": f"{s['name']} was {s['change']}: a second reviewer should look", "at": {"path": s["path"], "line": s.get("line", 0)}, "fingerprint": s["path"] + s["name"]}
        for s in data["change"]["symbols"]
        if any(w in s["name"].lower() for w in words)
    ]
    return {"title": "Risky words", "shape": "findings", "items": items}


request = json.load(sys.stdin)
json.dump({"manifest": MANIFEST} if request["op"] == "manifest" else {"report": report(request["params"], request["data"])}, sys.stdout)
