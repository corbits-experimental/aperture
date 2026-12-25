package main

import "sort"

func main() {
	players := []Player{
		{Handle: "nova", Score: 310},
		{Handle: source(), Score: 120},
		{Handle: "quill", Score: 250},
	}

	ranked := append([]Player(nil), players...)
	sort.Sort(byScore(ranked))

	sink("winner", ranked[0].Handle)
	sink("last-place", ranked[2].Handle)
	sink("podium", handles(ranked[:2]))
	sink("registered", handles(players))
}
