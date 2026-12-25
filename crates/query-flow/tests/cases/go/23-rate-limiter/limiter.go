package main

import (
	"sort"
	"sync"
)

type Limiter struct {
	mu    sync.Mutex
	max   int
	count map[string]int
}

func NewLimiter(max int) *Limiter {
	return &Limiter{max: max, count: map[string]int{}}
}

func (l *Limiter) Allow(key string) bool {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.count[key]++
	return l.count[key] <= l.max
}

func (l *Limiter) Count(key string) int {
	return l.count[key]
}

func (l *Limiter) Blocked() []string {
	return l.filter(func(n int) bool { return n > l.max })
}

func (l *Limiter) Under() []string {
	return l.filter(func(n int) bool { return n <= l.max })
}

func (l *Limiter) filter(keep func(int) bool) []string {
	var keys []string
	for k, n := range l.count {
		if keep(n) {
			keys = append(keys, k)
		}
	}
	sort.Strings(keys)
	return keys
}
