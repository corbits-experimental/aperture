package main

import "strings"

func main() {
	router := NewRouter()
	router.Handle("echo", func(args []string) string { return strings.Join(args, " ") })
	router.Handle("count", func(args []string) string { return strings.Repeat("*", len(args)) })
	router.Handle("greet", greet)

	input := source()

	sink("echo", router.Run("echo "+input))
	sink("count", router.Run("count "+input))
	sink("greet", router.Run("greet "+input+" and team"))
	sink("unknown", router.Run("delete "+input))
}
