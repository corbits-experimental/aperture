package main

import (
	"sort"
	"strconv"
	"strings"
)

type Row struct {
	Name     string
	Quantity int
	Site     string
}

func parseRows(raw string) []Row {
	var rows []Row
	for _, line := range strings.Split(raw, "\n") {
		fields := strings.Split(line, ",")
		if len(fields) != 3 {
			continue
		}
		qty, err := strconv.Atoi(fields[1])
		if err != nil {
			continue
		}
		rows = append(rows, Row{Name: fields[0], Quantity: qty, Site: fields[2]})
	}
	return rows
}

func sortByQuantity(rows []Row) {
	sort.Slice(rows, func(i, j int) bool { return rows[i].Quantity > rows[j].Quantity })
}
