class Node:
    def __init__(self, name, children=None):
        self.name = name
        self.children = children or []

    def walk(self, depth=0):
        yield depth, self.name
        for child in self.children:
            yield from child.walk(depth + 1)

    def find(self, predicate):
        return [name for _, name in self.walk() if predicate(name)]
