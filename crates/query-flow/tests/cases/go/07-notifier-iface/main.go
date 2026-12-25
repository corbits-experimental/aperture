package main

func main() {
	email := &EmailNotifier{From: "noreply@example.com"}
	sms := &SMSNotifier{}

	message := "Your code is " + source()
	broadcast([]Notifier{email}, message)
	broadcast([]Notifier{sms}, "Service window tonight")

	sink("email-outbox", email.Sent)
	sink("sms-outbox", sms.Sent)
	sink("email-from", email.From)
	sink("email-name", describe(email))
}
