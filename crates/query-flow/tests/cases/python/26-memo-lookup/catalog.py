from functools import lru_cache, cached_property


class Catalog:
    def __init__(self, entries):
        self.entries = entries

    @cached_property
    def index(self):
        return {key.lower(): value for key, value in self.entries.items()}

    def describe(self, key):
        return self.index.get(key.lower(), "not listed")


@lru_cache(maxsize=32)
def normalise(text):
    return " ".join(text.split())
