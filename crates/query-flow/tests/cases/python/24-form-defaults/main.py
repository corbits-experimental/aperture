from lab import source, sink


def create_ticket(subject, description="", assignee=None, labels=None):
    labels = list(labels or [])
    if not assignee:
        assignee = "triage"
    return {
        "subject": subject[:80] or "(no subject)",
        "description": description,
        "assignee": assignee,
        "labels": labels,
    }


def main():
    text = source()
    reported = create_ticket("Crash on save", description=text)
    sink("reported-description", reported["description"])
    sink("reported-subject", reported["subject"])

    untitled = create_ticket("", text)
    sink("untitled-subject", untitled["subject"])

    labelled = create_ticket("Follow up", labels=("bug", text))
    sink("labelled-labels", labelled["labels"])


main()
