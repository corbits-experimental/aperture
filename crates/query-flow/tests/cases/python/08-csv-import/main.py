import csv
import io

from lab import source, sink


def parse_contacts(text):
    reader = csv.DictReader(io.StringIO(text))
    for row in reader:
        yield {key: value.strip() for key, value in row.items()}


def main():
    upload = "name,phone,notes\n"
    upload += f"Ana,555-0100,{source()}\n"
    upload += "Ben,555-0101,prefers email\n"

    contacts = list(parse_contacts(upload))
    ana, ben = contacts

    sink("ana-notes", ana["notes"])
    sink("ben-notes", ben["notes"])
    sink("phone-book", {c["name"]: c["phone"] for c in contacts})
    sink("all-notes", "; ".join(c["notes"] for c in contacts))


main()
