package main

import (
	"errors"
	"fmt"
)

func retry(attempts int, op func(attempt int) (string, error)) (value string, tries int, err error) {
	for tries = 1; tries <= attempts; tries++ {
		value, err = op(tries)
		if err == nil {
			return value, tries, nil
		}
	}
	return "", attempts, fmt.Errorf("gave up: %w", err)
}

func main() {
	token := source()
	var lastSeen string

	value, tries, err := retry(3, func(n int) (string, error) {
		lastSeen = token
		if n < 2 {
			return "", errors.New("temporary outage")
		}
		return "session for " + token, nil
	})

	failed, _, failErr := retry(2, func(n int) (string, error) {
		return token, fmt.Errorf("attempt %d rejected for %s", n, token)
	})

	sink("session", value)
	sink("attempts", fmt.Sprintf("tries=%d err=%v seen=%t", tries, err, lastSeen != ""))
	sink("failed-value", failed)
	sink("failure", failErr)
}
