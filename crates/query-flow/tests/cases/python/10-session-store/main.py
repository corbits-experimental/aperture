
from lab import source, sink
from sessions import open_session


def main():
    journal = []
    with open_session("lee", journal) as session:
        session.data["cart"] = source()
        session.data["theme"] = "dark"
        sink("live-cart", session.data["cart"])

    sink("after-close", session.data.get("cart", ""))
    sink("journal-entry", journal[0]["cart"])
    sink("journal-theme", journal[0]["theme"])


main()
