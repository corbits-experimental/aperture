from lab import source, sink
from cache import TTLCache


def fetch_document(doc_id, store):
    return store[doc_id]


def main():
    store = {"doc-1": source(), "doc-2": "Quarterly numbers"}
    now = [1000.0]
    cache = TTLCache(ttl=30, clock=lambda: now[0])

    body = cache.get_or_load("doc-1", lambda key: fetch_document(key, store))
    sink("first-read", body)

    other = cache.get_or_load("doc-2", lambda key: fetch_document(key, store))
    sink("other-doc", other)

    store["doc-1"] = "redacted"
    now[0] += 5
    sink("cached-read", cache.get_or_load("doc-1", lambda key: fetch_document(key, store)))

    now[0] += 60
    sink("expired-read", cache.get_or_load("doc-1", lambda key: fetch_document(key, store)))


main()
