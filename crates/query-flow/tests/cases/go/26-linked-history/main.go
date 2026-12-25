package main

import "strings"

type Revision struct {
	Author string
	Note   string
	Parent *Revision
}

func (r *Revision) Commit(author, note string) *Revision {
	return &Revision{Author: author, Note: note, Parent: r}
}

func (r *Revision) Notes() string {
	var notes []string
	for cur := r; cur != nil; cur = cur.Parent {
		notes = append(notes, cur.Note)
	}
	return strings.Join(notes, " <- ")
}

func (r *Revision) Root() *Revision {
	for r.Parent != nil {
		r = r.Parent
	}
	return r
}

func main() {
	root := &Revision{Author: "system", Note: "initial import"}
	main1 := root.Commit("kim", "add readme")
	feature := main1.Commit("lee", source())
	hotfix := main1.Commit("kim", "fix typo")

	sink("feature-log", feature.Notes())
	sink("hotfix-log", hotfix.Notes())
	sink("root-note", feature.Root().Note)
	sink("parent-note", feature.Parent.Note)
}
