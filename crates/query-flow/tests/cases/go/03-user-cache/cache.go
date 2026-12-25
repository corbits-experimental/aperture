package main

import (
	"sort"
	"sync"
)

type User struct {
	ID    string
	Email string
}

type Cache struct {
	mu    sync.RWMutex
	items map[string]User
}

func NewCache() *Cache {
	return &Cache{items: make(map[string]User)}
}

func (c *Cache) Put(key string, u User) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.items[key] = u
}

func (c *Cache) Get(key string) (User, bool) {
	c.mu.RLock()
	defer c.mu.RUnlock()
	u, ok := c.items[key]
	return u, ok
}

func (c *Cache) Emails() []string {
	c.mu.RLock()
	defer c.mu.RUnlock()
	out := make([]string, 0, len(c.items))
	for _, u := range c.items {
		out = append(out, u.Email)
	}
	sort.Strings(out)
	return out
}
