package main

import (
	"errors"
	"fmt"
)

var ErrNotFound = errors.New("not found")

type QueryError struct {
	Table string
	Term  string
}

func (e *QueryError) Error() string {
	return fmt.Sprintf("query on %s failed", e.Table)
}

func (e *QueryError) Unwrap() error { return ErrNotFound }

func lookup(table, term string) error {
	return &QueryError{Table: table, Term: term}
}

func findUser(name string) error {
	if err := lookup("users", name); err != nil {
		return fmt.Errorf("find user: %w", err)
	}
	return nil
}

func openFile(name string) error {
	return fmt.Errorf("open %q: %w", name, ErrNotFound)
}

func main() {
	input := source()
	err := findUser(input)

	var qe *QueryError
	if errors.As(err, &qe) {
		sink("query-term", qe.Term)
	}
	sink("user-error", err.Error())
	sink("file-error", openFile(input).Error())
	sink("root-cause", errors.Unwrap(errors.Unwrap(err)))
}
