package main

import "strings"

type Command func(args []string) string

type Router struct {
	commands map[string]Command
}

func NewRouter() *Router {
	return &Router{commands: map[string]Command{}}
}

func (r *Router) Handle(name string, c Command) {
	r.commands[name] = c
}

func (r *Router) Run(line string) string {
	fields := strings.Fields(line)
	if len(fields) == 0 {
		return "empty command"
	}
	cmd, ok := r.commands[fields[0]]
	if !ok {
		return "unknown command"
	}
	return cmd(fields[1:])
}
