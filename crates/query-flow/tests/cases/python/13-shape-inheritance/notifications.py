class Notification:
    def __init__(self, recipient, body):
        self.recipient = recipient
        self.body = body

    def header(self):
        return f"To: {self.recipient}"

    def content(self):
        return self.body

    def render(self):
        return self.header() + "\n" + self.content()


class EmailNotification(Notification):
    def header(self):
        return super().header() + "\nSubject: Notice"


class SmsNotification(Notification):
    def content(self):
        return f"You have a new message ({len(self.body)} chars)"


class AuditNotification(EmailNotification):
    def content(self):
        return "[body withheld]"
