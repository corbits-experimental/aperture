from templates import fill


def deliver(outbox, to, subject, body, **metadata):
    outbox.append({"to": to, "subject": subject, "body": body, "metadata": metadata})


def send_welcome(outbox, to, **context):
    subject = fill("Welcome to the {plan} plan", **context)
    body = fill("Hi {first_name},\nthanks for joining.", **context)
    deliver(outbox, to, subject, body, template="welcome", plan=context["plan"], name=context["first_name"])
