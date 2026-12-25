from itertools import groupby
from operator import itemgetter

from lab import source, sink


def main():
    items = [
        {"sku": "A1", "category": "tools", "label": "Hammer", "qty": 4},
        {"sku": "B7", "category": "paint", "label": source(), "qty": 2},
        {"sku": "A9", "category": "tools", "label": "Wrench", "qty": 0},
    ]
    items.sort(key=itemgetter("category", "sku"))

    grouped = {
        category: list(group)
        for category, group in groupby(items, key=itemgetter("category"))
    }

    sink("paint-labels", [item["label"] for item in grouped["paint"]])
    sink("tool-labels", [item["label"] for item in grouped["tools"]])
    sink("catalogue", sorted(grouped.items()))
    cheapest_first = sorted(items, key=itemgetter("qty"), reverse=True)
    sink("top-stock", cheapest_first[0]["label"])


main()
