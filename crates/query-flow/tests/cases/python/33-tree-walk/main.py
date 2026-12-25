from lab import source, sink
from tree import Node


def main():
    reports = Node("reports", [Node(source()), Node("archive")])
    assets = Node("assets", [Node("logo.png")])
    root = Node("home", [reports, assets])

    outline = "\n".join("  " * depth + name for depth, name in root.walk())
    sink("outline", outline)
    sink("asset-names", [name for _, name in assets.walk()])
    sink("non-images", root.find(lambda n: not n.endswith(".png")))
    sink("png-files", root.find(lambda n: n.endswith(".png")))


main()
