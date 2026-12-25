from collections import namedtuple

Entry = namedtuple("Entry", "amount memo")


class Account:
    def __init__(self, name, balance=0):
        self.name = name
        self.balance = balance
        self.entries = []

    def post(self, amount, memo):
        self.balance += amount
        self.entries.append(Entry(amount, memo))

    def statement(self):
        lines = [f"{e.amount:+} {e.memo}" for e in self.entries]
        return "\n".join([self.name, *lines])


def transfer(src, dst, amount, memo=""):
    src.post(-amount, f"transfer out: {memo}")
    dst.post(amount, memo or "transfer in")
