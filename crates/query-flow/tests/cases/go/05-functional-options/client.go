package main

import "time"

type Client struct {
	baseURL   string
	apiKey    string
	userAgent string
	timeout   time.Duration
}

type Option func(*Client)

func WithAPIKey(key string) Option {
	return func(c *Client) { c.apiKey = key }
}

func WithUserAgent(ua string) Option {
	return func(c *Client) { c.userAgent = ua }
}

func NewClient(baseURL string, opts ...Option) *Client {
	c := &Client{baseURL: baseURL, timeout: 10 * time.Second}
	for _, opt := range opts {
		opt(c)
	}
	return c
}

func (c *Client) Headers() map[string]string {
	return map[string]string{
		"Authorization": "Bearer " + c.apiKey,
		"User-Agent":    c.userAgent,
	}
}
