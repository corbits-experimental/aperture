from lab import source, sink
from notifications import EmailNotification, SmsNotification, AuditNotification


def main():
    body = source()
    email = EmailNotification("ops@example.com", body)
    sms = SmsNotification("+15550100", body)
    audit = AuditNotification("audit-log", body)

    sink("email-render", email.render())
    sink("sms-render", sms.render())
    sink("audit-render", audit.render())
    sink("sms-stored-body", sms.body)


main()
