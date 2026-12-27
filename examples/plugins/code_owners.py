"""Example plugin: which team owns each file, by the project's CODEOWNERS.

With a [[fact]] its answer becomes a word of the query language, for every
query, check and rule of the project:

    [[plugin]]
    name = "code-owners"
    command = ["python3", "examples/plugins/code_owners.py"]

    [[fact]]
    word = "team"
    of = "file"
    type = "text"
    analysis = "code-owners"
    field = "team"
    otherwise = "nobody"

    aperture ask 'find files f where f.team = "nobody" and f.risk > 50'
"""

import fnmatch
import json
import pathlib
import sys

MANIFEST = {"id": "code-owners", "question": "Which team owns each file?", "reads": ["files"]}


def rules():
    for place in ("CODEOWNERS", ".github/CODEOWNERS", "docs/CODEOWNERS"):
        if (file := pathlib.Path(place)).exists():
            lines = (line.split("#")[0].split() for line in file.read_text().splitlines())
            return [(words[0], words[1]) for words in lines if len(words) > 1]
    return []


def fits(path, pattern):
    anchored, pattern = "/" in pattern.rstrip("/"), pattern.lstrip("/")
    below = pattern + "*" if pattern.endswith("/") else pattern
    return any(fnmatch.fnmatch(path, start + end) for start in ([""] if anchored else ["", "*/"]) for end in (below, pattern.rstrip("/") + "/*"))


def report(params, data):
    items, all_rules = [], rules()
    for f in data["files"]:
        # The last rule that fits decides.
        if team := next((team for pattern, team in reversed(all_rules) if fits(f["path"], pattern)), None):
            items.append({"label": f["path"], "value": 1, "at": {"path": f["path"]}, "extra": {"team": team}})
    return {"title": "Code owners", "shape": "ranking", "metric": "files", "items": items}


request = json.load(sys.stdin)
if request["op"] == "manifest":
    json.dump({"manifest": MANIFEST}, sys.stdout)
else:
    json.dump({"report": report(request["params"], request["data"])}, sys.stdout)
