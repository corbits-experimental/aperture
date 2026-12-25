package main

func main() {
	cache := NewCache()
	cache.Put("u1", User{ID: "u1", Email: "alice@example.com"})

	before, _ := cache.Get("u1")

	updated := before
	updated.Email = source()
	cache.Put("u2", updated)

	first, _ := cache.Get("u1")
	second, _ := cache.Get("u2")
	sink("first-user", first)
	sink("second-user", second)
	sink("earlier-copy", before)
	sink("all-emails", cache.Emails())
}
