package main

import (
	"fmt"
	"strings"
)

type Logger struct {
	prefix string
	lines  []string
}

func (l *Logger) Logf(format string, args ...any) {
	l.lines = append(l.lines, l.prefix+fmt.Sprintf(format, args...))
}

func (l Logger) WithPrefix(p string) Logger {
	l.prefix = p
	l.lines = nil
	return l
}

func (l *Logger) Dump() string {
	return strings.Join(l.lines, "\n")
}

type OrderService struct {
	Logger
	lastCustomer string
}

func (s *OrderService) Place(customer string, qty int) {
	s.lastCustomer = customer
	s.Logf("order placed by %s qty=%d", customer, qty)
}

func main() {
	orders := &OrderService{Logger: Logger{prefix: "[orders] "}}
	billing := orders.WithPrefix("[billing] ")

	orders.Place(source(), 2)
	billing.Logf("invoice run started")

	sink("orders-log", orders.Dump())
	sink("billing-log", billing.Dump())
	sink("prefix", orders.prefix)
	sink("last-customer", orders.lastCustomer)
}
