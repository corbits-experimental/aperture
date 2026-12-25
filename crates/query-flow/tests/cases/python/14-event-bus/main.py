from collections import defaultdict

from lab import source, sink


class EventBus:
    def __init__(self):
        self._subscribers = defaultdict(list)
        self.last = {}

    def subscribe(self, topic, callback):
        self._subscribers[topic].append(callback)

    def publish(self, topic, payload):
        self.last[topic] = payload
        for callback in self._subscribers.get(topic, []):
            callback(payload)


def main():
    bus = EventBus()
    orders, payments, metrics = [], [], []

    bus.subscribe("order.created", orders.append)
    bus.subscribe("payment.received", payments.append)
    bus.subscribe("order.created", lambda event: metrics.append(event["id"]))

    bus.publish("order.created", {"id": 42, "note": source()})
    bus.publish("payment.received", {"id": 42, "amount": "19.99"})

    sink("order-inbox", orders[0]["note"])
    sink("payment-inbox", payments)
    sink("metric-ids", metrics)
    sink("replay-order", bus.last.get("order.created"))


main()
