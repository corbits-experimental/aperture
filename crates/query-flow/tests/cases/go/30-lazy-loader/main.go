package main

import (
	"strings"
	"sync"
)

type Lazy struct {
	once  sync.Once
	load  func() string
	value string
}

func (l *Lazy) Get() string {
	l.once.Do(func() { l.value = l.load() })
	return l.value
}

func constant(s string) func() string {
	return func() string { return s }
}

func main() {
	current := "default-key"
	early := &Lazy{load: func() string { return current }}
	early.Get()

	current = source()
	late := &Lazy{load: func() string { return current }}
	fixed := &Lazy{load: constant("static-key")}
	quoted := &Lazy{load: constant(strings.ToLower(current))}

	sink("early", early.Get())
	sink("late", late.Get())
	sink("fixed", fixed.Get())
	sink("quoted", quoted.Get())
}
