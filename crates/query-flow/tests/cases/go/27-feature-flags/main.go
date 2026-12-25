package main

func main() {
	env := map[string]string{
		"BANNER_TEXT": source(),
		"BETA":        "false",
	}
	flags := loadFlags(env)

	sink("banner", flags.Banner())
	sink("beta-banner", flags.BetaBanner())
	sink("title", flags.Title)
	sink("settings", flags)
}
