package main

func main() {
	limiter := NewLimiter(2)
	client := source()

	for i := 0; i < 3; i++ {
		limiter.Allow(client)
	}
	limiter.Allow("healthcheck")

	sink("blocked-clients", limiter.Blocked())
	sink("hits", limiter.Count(client))
	sink("allowed-clients", limiter.Under())
	sink("first-blocked", limiter.Blocked()[0])
}
