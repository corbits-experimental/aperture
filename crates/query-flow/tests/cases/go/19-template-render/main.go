package main

func main() {
	vars := map[string]string{
		"name":    source(),
		"company": "Initech",
		"footer":  "Unsubscribe at any time.",
	}

	subject := render("{name}, news from {company}", vars)
	body := render("Hi {name}, thanks for joining {company}.", vars)

	vars["name"] = "there"
	preview := render("Hi {name}!", vars)

	sink("subject", subject)
	sink("body", body)
	sink("preview", preview)
	sink("footer", vars["footer"])
}
