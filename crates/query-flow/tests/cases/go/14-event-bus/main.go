package main

type Event struct {
	Topic string
	Body  string
}

type Bus struct {
	subs map[string][]func(Event)
}

func NewBus() *Bus {
	return &Bus{subs: map[string][]func(Event){}}
}

func (b *Bus) Subscribe(topic string, fn func(Event)) {
	b.subs[topic] = append(b.subs[topic], fn)
}

func (b *Bus) Publish(e Event) {
	for _, fn := range b.subs[e.Topic] {
		fn(e)
	}
}

func main() {
	bus := NewBus()
	var payments, shipping []string
	count := 0

	bus.Subscribe("payment", func(e Event) { payments = append(payments, e.Body) })
	bus.Subscribe("shipping", func(e Event) { shipping = append(shipping, e.Body) })
	bus.Subscribe("payment", func(e Event) { count++ })

	bus.Publish(Event{Topic: "payment", Body: "card " + source()})
	bus.Publish(Event{Topic: "shipping", Body: "parcel dispatched"})

	sink("payments", payments)
	sink("shipping", shipping)
	sink("payment-count", count)
	sink("latest-payment", payments[len(payments)-1])
}
