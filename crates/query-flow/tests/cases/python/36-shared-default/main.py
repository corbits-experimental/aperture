from lab import source, sink


def add_recipient(address, recipients=[]):
    recipients.append(address)
    return recipients


def build_headers(extra=None):
    headers = {"Accept": "application/json"}
    if extra:
        headers.update(extra)
    return headers


def main():
    first = add_recipient(source())
    second = add_recipient("billing@example.com")
    third = add_recipient("audit@example.com", [])

    sink("second-list", second)
    sink("third-list", third)

    traced = build_headers({"X-Trace": first[0]})
    plain = build_headers()
    sink("traced-headers", traced)
    sink("plain-headers", plain)


main()
