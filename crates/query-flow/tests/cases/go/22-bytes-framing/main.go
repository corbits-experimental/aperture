package main

import (
	"bufio"
	"bytes"
	"fmt"
	"log"
)

func main() {
	var wire bytes.Buffer
	w := bufio.NewWriter(&wire)
	fmt.Fprintf(w, "X-Trace: %s\n", "abc123")
	fmt.Fprintf(w, "X-User: %s\n", source())
	fmt.Fprint(w, "\nbody: status check\n")
	if err := w.Flush(); err != nil {
		log.Fatal(err)
	}

	headers := map[string]string{}
	var body []byte
	sc := bufio.NewScanner(&wire)
	inBody := false
	for sc.Scan() {
		line := sc.Bytes()
		switch {
		case inBody:
			body = append(body, line...)
		case len(line) == 0:
			inBody = true
		default:
			if key, val, ok := bytes.Cut(line, []byte(": ")); ok {
				headers[string(key)] = string(val)
			}
		}
	}

	sink("trace", headers["X-Trace"])
	sink("user", headers["X-User"])
	sink("body", string(body))
	sink("headers", headers)
}
