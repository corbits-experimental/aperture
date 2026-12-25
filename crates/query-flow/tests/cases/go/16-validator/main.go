package main

import (
	"fmt"
	"strings"
)

var allowedRoles = []string{"viewer", "editor", "owner"}

func normaliseRole(role string) string {
	for _, r := range allowedRoles {
		if strings.EqualFold(r, role) {
			return r
		}
	}
	return "viewer"
}

func checkComment(text string) (string, []string) {
	var problems []string
	cleaned := strings.TrimSpace(text)
	if len(cleaned) > 500 {
		problems = append(problems, "too long")
	}
	if strings.Contains(cleaned, "<script") {
		problems = append(problems, "markup not allowed")
		cleaned = ""
	}
	return cleaned, problems
}

func main() {
	input := source()
	role := normaliseRole(input)
	comment, problems := checkComment("  " + input + "  ")
	blocked, reasons := checkComment("<script>" + input)

	sink("role", role)
	sink("comment", comment)
	sink("blocked", blocked)
	sink("report", fmt.Sprintf("%d problems, %v", len(problems)+len(reasons), reasons))
}
