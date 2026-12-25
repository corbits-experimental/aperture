import json

from lab import source, sink
from models import Order


def main():
    order = Order(order_id=9001, instructions=source(), internal_note="fragile")
    wire = json.dumps(order.to_dict())
    received = Order.from_dict(json.loads(wire))

    sink("wire-format", wire)
    sink("received-instructions", received.instructions)
    sink("received-note", received.internal_note)
    sink("received-id", str(received.order_id))


main()
