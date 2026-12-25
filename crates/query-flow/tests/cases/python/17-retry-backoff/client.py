class TransientError(Exception):
    pass


class FlakyClient:
    def __init__(self, failures):
        self.failures = failures
        self.errors = []
        self.delivered = []

    def send(self, url, body):
        if self.failures > 0:
            self.failures -= 1
            raise TransientError(f"timeout calling {url}")
        self.delivered.append(body)
        return {"url": url, "echo": body, "status": 200}


def retry(operation, attempts=3):
    last = None
    for _ in range(attempts):
        try:
            return operation()
        except TransientError as exc:
            last = exc
    raise last
