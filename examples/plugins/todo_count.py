"""Example plugin: which files have the most comments containing a word?

Add it to aperture.toml, review it, then run `aperture trust`:

    [[plugin]]
    name = "todo"
    command = ["python3", "examples/plugins/todo_count.py"]

A plugin is any program. It gets one JSON request on standard input and prints
one JSON answer. "manifest" asks what it does; "run" asks for a report. It is
then an analysis like any other: `aperture analyze todo-count word=FIXME`, in
every output format, and for agents through MCP.
"""

import collections
import json
import sys

MANIFEST = {
    "id": "todo-count",
    "question": "Which files have the most comments containing a word?",
    "reads": ["comments"],  # what `data` will contain
    "params": [{"name": "word", "help": "text to look for", "default": "TODO"}],
}


def report(params, data):
    count, first = collections.Counter(), {}
    for c in data["comments"]:
        if n := c["text"].count(params["word"]):
            count[c["path"]] += n
            first.setdefault(c["path"], c["line"])
    items = [{"label": p, "value": n, "at": {"path": p, "line": first[p]}, "extra": {}} for p, n in count.most_common()]
    return {"title": f"Comments with {params['word']}", "shape": "ranking", "metric": "comments", "items": items, "omitted": 0, "notes": []}


request = json.load(sys.stdin)
if request["op"] == "manifest":
    answer = {"manifest": MANIFEST}
else:
    answer = {"report": report(request["params"], request["data"])}
json.dump(answer, sys.stdout)
