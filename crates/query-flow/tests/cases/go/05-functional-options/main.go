package main

func main() {
	secret := source()

	primary := NewClient("https://api.example.com",
		WithAPIKey(secret),
		WithUserAgent("reporter/1.0"),
	)
	fallback := NewClient("https://backup.example.com",
		WithUserAgent("reporter/1.0"),
		WithAPIKey("anonymous"),
	)

	sink("primary-headers", primary.Headers())
	sink("fallback-headers", fallback.Headers())
	sink("primary-agent", primary.userAgent)
}
