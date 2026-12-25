package main

import "strings"

type Recorder struct {
	events []string
}

func (r *Recorder) Record(event string) {
	r.events = append(r.events, event)
}

func process(r *Recorder, name string) (status string) {
	current := "starting"
	defer r.Record(current)
	defer func() {
		r.Record("finished " + current)
		status = strings.TrimSpace(status)
	}()

	current = name
	status = "ok "
	return status
}

func rename(name string) (result string) {
	defer func() {
		if result == "" {
			result = "unnamed"
		}
	}()
	result = name
	return "archived"
}

func main() {
	rec := &Recorder{}
	input := source()
	status := process(rec, input)

	sink("status", status)
	sink("last-event", rec.events[len(rec.events)-1])
	sink("first-event", rec.events[0])
	sink("renamed", rename(input))
}
