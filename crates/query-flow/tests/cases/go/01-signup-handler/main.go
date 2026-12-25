package main

import "fmt"

func main() {
	form := map[string]string{
		"username": source(),
		"plan":     "free",
		"referrer": "newsletter",
	}
	req, err := parseSignup(form)
	if err != nil {
		fmt.Println("signup failed:", err)
		return
	}
	account := newAccount(req)
	sink("display-name", account.DisplayName)
	sink("plan", account.Plan)
	sink("welcome", welcomeMessage(account))
	sink("audit", auditLine(req))
}
