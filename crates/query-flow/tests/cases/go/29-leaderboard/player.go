package main

type Player struct {
	Handle string
	Score  int
}

type byScore []Player

func (s byScore) Len() int           { return len(s) }
func (s byScore) Less(i, j int) bool { return s[i].Score > s[j].Score }
func (s byScore) Swap(i, j int)      { s[i], s[j] = s[j], s[i] }

func handles(players []Player) []string {
	var out []string
	for _, p := range players {
		out = append(out, p.Handle)
	}
	return out
}
