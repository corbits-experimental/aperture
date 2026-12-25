from lab import source, sink
from mailer import send_welcome


def main():
    outbox = []
    send_welcome(outbox, "new.user@example.com", first_name=source(), plan="pro")
    message = outbox[0]

    sink("message-body", message["body"])
    sink("message-subject", message["subject"])
    sink("message-to", message["to"])
    sink("message-metadata", message["metadata"])


main()
