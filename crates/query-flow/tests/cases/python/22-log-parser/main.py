import re
from collections import Counter

from lab import source, sink

LINE = re.compile(r"(?P<level>[A-Z]+) \[(?P<module>\w+)\] (?P<message>.*)")


def parse(lines):
    for line in lines:
        match = LINE.match(line)
        if match:
            yield match


def main():
    log = [
        "INFO [auth] session opened",
        f"ERROR [billing] {source()}",
        "ERROR [billing] card declined",
        "not a log line",
    ]
    records = list(parse(log))
    errors = [m["message"] for m in records if m["level"] == "ERROR"]

    sink("first-error", errors[0])
    sink("last-error", errors[-1])
    sink("module-counts", Counter(m.group("module") for m in records))
    sink("error-report", "\n".join(errors))


main()
