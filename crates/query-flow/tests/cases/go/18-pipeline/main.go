package main

import (
	"strings"
	"sync"
)

func produce(items []string) <-chan string {
	out := make(chan string)
	go func() {
		defer close(out)
		for _, it := range items {
			out <- it
		}
	}()
	return out
}

func transform(in <-chan string, fn func(string) string) <-chan string {
	out := make(chan string)
	go func() {
		defer close(out)
		for v := range in {
			out <- fn(v)
		}
	}()
	return out
}

func collect(in <-chan string, dst *[]string, wg *sync.WaitGroup) {
	defer wg.Done()
	for v := range in {
		*dst = append(*dst, v)
	}
}

func main() {
	var urgent, routine []string
	var wg sync.WaitGroup
	wg.Add(2)

	go collect(transform(produce([]string{"disk full", source()}), strings.ToUpper), &urgent, &wg)
	go collect(transform(produce([]string{"heartbeat", "rotate logs"}), strings.TrimSpace), &routine, &wg)
	wg.Wait()

	sink("urgent", urgent)
	sink("routine", routine)
	sink("first-urgent", urgent[0])
	sink("last-urgent", urgent[len(urgent)-1])
}
