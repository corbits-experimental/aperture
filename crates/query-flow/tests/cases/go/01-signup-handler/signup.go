package main

import (
	"errors"
	"fmt"
	"strings"
)

type SignupRequest struct {
	Username string
	Plan     string
	Referrer string
}

type Account struct {
	DisplayName string
	Plan        string
	Active      bool
}

func parseSignup(form map[string]string) (SignupRequest, error) {
	req := SignupRequest{
		Username: strings.TrimSpace(form["username"]),
		Plan:     form["plan"],
		Referrer: form["referrer"],
	}
	if req.Username == "" {
		return req, errors.New("username is required")
	}
	return req, nil
}

func newAccount(req SignupRequest) Account {
	return Account{DisplayName: req.Username, Plan: req.Plan, Active: true}
}

func welcomeMessage(a Account) string {
	return fmt.Sprintf("Welcome, %s! You are on the %s plan.", a.DisplayName, a.Plan)
}

func auditLine(req SignupRequest) string {
	return fmt.Sprintf("signup referrer=%s nameLength=%d", req.Referrer, len(req.Username))
}
