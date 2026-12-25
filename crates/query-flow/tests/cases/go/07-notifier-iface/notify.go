package main

import "fmt"

type Notifier interface {
	Name() string
	Notify(message string) error
}

type EmailNotifier struct {
	From string
	Sent []string
}

func (e *EmailNotifier) Name() string { return "email" }

func (e *EmailNotifier) Notify(message string) error {
	e.Sent = append(e.Sent, fmt.Sprintf("from=%s body=%s", e.From, message))
	return nil
}

type SMSNotifier struct {
	Sent []string
}

func (s *SMSNotifier) Name() string { return "sms" }

func (s *SMSNotifier) Notify(message string) error {
	if len(message) > 160 {
		message = message[:160]
	}
	s.Sent = append(s.Sent, message)
	return nil
}

func broadcast(targets []Notifier, message string) {
	for _, t := range targets {
		if err := t.Notify(message); err != nil {
			fmt.Println(t.Name(), "failed:", err)
		}
	}
}

func describe(n Notifier) string {
	return "notifier:" + n.Name()
}
