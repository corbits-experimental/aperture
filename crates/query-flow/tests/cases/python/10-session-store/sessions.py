import contextlib


class Session:
    def __init__(self, user):
        self.user = user
        self.data = {}
        self.closed = False


@contextlib.contextmanager
def open_session(user, journal):
    session = Session(user)
    try:
        yield session
    finally:
        journal.append(dict(session.data))
        session.data.clear()
        session.closed = True
