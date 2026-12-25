package main

import (
	"fmt"
	"strings"
)

func source() string { return "T41NT" }
func sink(id string, value any) {
	word := "NO"
	if strings.Contains(strings.ToLower(fmt.Sprintf("%+v", value)), "t41nt") {
		word = "YES"
	}
	fmt.Println(word, id)
}
