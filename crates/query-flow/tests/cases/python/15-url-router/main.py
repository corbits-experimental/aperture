import re

from lab import source, sink

ROUTES = []


def route(pattern):
    def add(handler):
        ROUTES.append((re.compile(pattern), handler))
        return handler

    return add


@route(r"^/users/(?P<user_id>\d+)/search/(?P<term>.+)$")
def search(user_id, term):
    sink("search-term", term)
    sink("search-user", user_id)
    return {"user": int(user_id), "query": term.lower()}


@route(r"^/health$")
def health():
    return {"status": "ok"}


def dispatch(path):
    for pattern, handler in ROUTES:
        match = pattern.match(path)
        if match:
            return handler(**match.groupdict())
    return {"status": "not found"}


def main():
    result = dispatch("/users/77/search/" + source())
    sink("search-response", result["query"])
    sink("health-response", dispatch("/health"))


main()
