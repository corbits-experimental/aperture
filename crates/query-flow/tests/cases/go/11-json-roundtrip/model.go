package main

type Profile struct {
	Name     string   `json:"name"`
	Nickname string   `json:"nickname"`
	Password string   `json:"-"`
	Tags     []string `json:"tags"`
}

type PublicProfile struct {
	Name string
	Tags []string
}

func toPublic(p Profile) PublicProfile {
	return PublicProfile{Name: p.Name, Tags: p.Tags}
}
