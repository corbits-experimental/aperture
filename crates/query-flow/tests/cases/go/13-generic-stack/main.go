package main

import "strings"

func main() {
	history := &Stack[string]{}
	undone := &Stack[string]{}

	history.Push("open document")
	history.Push("type " + source())
	history.Push("paste table")
	history.Push("save")

	if op, ok := history.Pop(); ok {
		undone.Push(op)
	}

	remaining := Map(history.Items(), strings.ToUpper)
	lengths := Map(history.Items(), func(s string) int { return len(s) })

	sink("redo", undone.Items())
	sink("remaining", remaining)
	sink("lengths", lengths)
	sink("typed-entry", history.Items()[1])
}
