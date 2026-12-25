from collections import deque

from lab import source, sink


class RecentRequests:
    def __init__(self, size=2):
        self.items = deque(maxlen=size)

    def add(self, item):
        self.items.append(item)

    def dump(self):
        return list(self.items)


def main():
    recent = RecentRequests(size=2)
    recent.add(source())
    sink("window-initial", recent.dump())

    recent.add("GET /status")
    sink("window-two", recent.dump())

    recent.add("GET /metrics")
    sink("window-rolled", recent.dump())
    sink("window-size", len(recent.items))


main()
