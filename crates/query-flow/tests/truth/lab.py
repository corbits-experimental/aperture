def source():
    return "T41NT"


def sink(id, value):
    seen = set()

    def has(v):
        if isinstance(v, bytes):
            v = v.decode("utf-8", "replace")
        if isinstance(v, str):
            return "t41nt" in v.lower()
        if id_(v) in seen:
            return False
        seen.add(id_(v))
        if isinstance(v, dict):
            return any(has(a) or has(b) for a, b in v.items())
        if isinstance(v, (list, tuple, set, frozenset)):
            return any(has(x) for x in v)
        if isinstance(v, BaseException):
            return has(str(v))
        return hasattr(v, "__dict__") and any(has(x) for x in vars(v).values())

    print(("YES " if has(value) else "NO ") + id)


id_ = id
