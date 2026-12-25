import functools

from lab import source, sink
from client import FlakyClient, retry


def main():
    client = FlakyClient(failures=2)
    send = functools.partial(client.send, "https://hooks.internal/notify")

    reply = retry(lambda: send(body=source()), attempts=5)

    sink("reply-echo", reply["echo"])
    sink("reply-url", reply["url"])
    sink("error-log", client.errors)
    sink("sent-bodies", client.delivered)


main()
