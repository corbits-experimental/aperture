from lab import source, sink


def format_row(label, value, width=12, prefix=""):
    return f"{prefix}{label:<{width}}| {value}"


def build_report(title, rows, *, footer="end of report"):
    lines = [title.upper(), "-" * len(title)]
    lines.extend(format_row(label, value) for label, value in rows)
    lines.append(footer)
    return lines


def main():
    customer = source()
    rows = [("Customer", customer), ("Orders", 14), ("Region", "EMEA")]
    report = build_report("Monthly summary", rows, footer=f"prepared for {customer}")

    sink("full-report", "\n".join(report))
    sink("title-line", report[0])
    sink("last-line", report[-1])
    sink("name-column", format_row("Name length", len(customer), prefix="> "))


main()
