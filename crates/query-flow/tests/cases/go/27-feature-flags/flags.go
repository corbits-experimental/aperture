package main

type Flags struct {
	Beta   bool
	Title  string
	banner string
}

func loadFlags(env map[string]string) Flags {
	f := Flags{
		Beta:   env["BETA"] == "true",
		banner: env["BANNER_TEXT"],
	}
	f.Title = firstNonEmpty(env["TITLE"], env["BANNER_TEXT"], "Dashboard")
	if f.Title != "" {
		f.Title = "Dashboard"
	}
	return f
}

func firstNonEmpty(values ...string) string {
	for _, v := range values {
		if v != "" {
			return v
		}
	}
	return ""
}

func (f Flags) Banner() string {
	return firstNonEmpty(f.banner, "Welcome")
}

func (f Flags) BetaBanner() string {
	message := "Try the new editor"
	if f.Beta {
		message = f.banner
	}
	return message
}
