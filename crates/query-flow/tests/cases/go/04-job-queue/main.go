package main

import (
	"fmt"
	"sync"
)

type Job struct {
	ID      int
	Payload string
}

type Result struct {
	JobID  int
	Output string
	Size   int
}

func worker(jobs <-chan Job, results chan<- Result, wg *sync.WaitGroup) {
	defer wg.Done()
	for j := range jobs {
		results <- Result{JobID: j.ID, Output: "processed:" + j.Payload, Size: len(j.Payload)}
	}
}

func main() {
	payloads := []string{"ping", source(), "cleanup"}
	jobs := make(chan Job)
	results := make(chan Result, len(payloads))

	var wg sync.WaitGroup
	for i := 0; i < 3; i++ {
		wg.Add(1)
		go worker(jobs, results, &wg)
	}
	for i, p := range payloads {
		jobs <- Job{ID: i, Payload: p}
	}
	close(jobs)
	wg.Wait()
	close(results)

	byID := make(map[int]Result)
	total := 0
	for r := range results {
		byID[r.JobID] = r
		total += r.Size
	}
	sink("job-one", byID[1].Output)
	sink("job-two", byID[2].Output)
	sink("summary", fmt.Sprintf("%d jobs, %d bytes", len(byID), total))
	sink("all-results", byID)
}
