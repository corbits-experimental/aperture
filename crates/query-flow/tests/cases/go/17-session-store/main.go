package main

func main() {
	store := newStore()
	alice := store.Create("alice")
	bob := store.Create("bob")

	store.Set(alice, "csrf", source())
	store.Set(alice, "theme", "dark")
	store.Set(bob, "csrf", "bob-token")

	sink("alice-csrf", store.Value(alice, "csrf"))
	sink("alice-theme", store.Value(alice, "theme"))
	sink("bob-csrf", store.Value(bob, "csrf"))
	sink("alice-session", store.Snapshot(alice))
}
