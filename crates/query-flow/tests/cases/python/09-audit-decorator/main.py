import functools

from lab import source, sink

AUDIT = []


def audited(*, redact=()):
    def wrap(func):
        @functools.wraps(func)
        def inner(*args, **kwargs):
            safe = {k: ("***" if k in redact else v) for k, v in kwargs.items()}
            AUDIT.append((func.__name__, args, safe))
            return func(*args, **kwargs)

        return inner

    return wrap


@audited(redact=("password",))
def login(username, password=None):
    return {"user": username, "ok": bool(password)}


@audited()
def change_password(username, password=None):
    return f"password updated for {username}"


def main():
    secret = source()
    result = login("kim", password=secret)
    sink("login-result", result)
    sink("login-audit", repr(AUDIT))
    message = change_password("kim", password=secret)
    sink("change-message", message)
    sink("change-audit", repr(AUDIT[-1]))


main()
