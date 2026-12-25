from lab import source, sink
from exporters import get_exporter


def main():
    record = {"id": "c-204", "comment": source(), "score": 4}
    for kind in ("text", "summary"):
        exporter = get_exporter(kind)
        if kind == "text":
            sink("text-export", exporter.export(record))
        else:
            sink("summary-export", exporter.export(record))

    sink("row-export", get_exporter("row").export(record))
    sink("fallback-export", get_exporter("xml").export(record))


main()
