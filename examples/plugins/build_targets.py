"""Supply a build-target entity and its sources without projecting a report.

build-targets.json maps each target name to its files and optional owner.
"""
import json
import pathlib
import sys

request = json.load(sys.stdin)
manifest = {
    "id": "build-targets",
    "question": "Which source files are inputs to each build target?",
    "predicate_cache": {"version": 1, "files": ["build-targets.json"]},
    "predicates": [
        {"name": "build.inputs", "word": "compiles", "version": 1,
         "key": ["entity:targets", "file"]},
        {"name": "build.owner", "word": "maintainer", "version": 1,
         "key": ["entity:targets"], "value": "text"},
    ],
}
if request["op"] == "manifest":
    json.dump({"manifest": manifest}, sys.stdout)
else:
    path = pathlib.Path("build-targets.json")
    text = (request["inputs"][str(path)] if "inputs" in request else
            path.read_text() if path.exists() else None)
    data = json.loads(text) if text is not None else {}
    if request["op"] == "predicate":
        rows = []
        for name, target in data.items():
            source = {"certain": True, "evidence": [f"{path}:{name}"]}
            if request["predicate"] == "build.inputs":
                rows.extend(dict(source, key=[name, file]) for file in target["files"])
            elif "owner" in target:
                rows.append(dict(source, key=[name], value=target["owner"]))
        json.dump({"batch": {"coverage": "complete" if text is not None else "unknown",
                             "scope": str(path), "rows": rows}}, sys.stdout)
    else:
        json.dump({"report": {"title": "Build targets", "shape": "table",
                             "columns": ["target", "files"],
                             "rows": [[name, v["files"]] for name, v in data.items()]}}, sys.stdout)
