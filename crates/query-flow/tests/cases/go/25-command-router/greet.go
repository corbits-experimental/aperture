package main

func greet(args []string) string {
	if len(args) == 0 {
		return "hello"
	}
	return "hello " + args[0]
}
