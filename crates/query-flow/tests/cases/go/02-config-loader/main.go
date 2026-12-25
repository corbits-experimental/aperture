package main

import (
	"bufio"
	"strings"
)

type Config struct {
	Host    string
	Token   string
	Region  string
	Retries string
}

func load(text string) Config {
	cfg := Config{Region: "eu-west-1", Retries: "3"}
	scanner := bufio.NewScanner(strings.NewReader(text))
	for scanner.Scan() {
		line := strings.TrimSpace(scanner.Text())
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		key, value, found := strings.Cut(line, "=")
		if !found {
			continue
		}
		switch key {
		case "host":
			cfg.Host = value
		case "token":
			cfg.Token = value
		case "retries":
			cfg.Retries = value
		}
	}
	return cfg
}

func redacted(c Config) Config {
	c.Token = "****"
	return c
}

func main() {
	input := "# service settings\nhost=api.internal\ntoken=" + source() + "\nretries=5\n"
	cfg := load(input)
	safe := redacted(cfg)
	sink("token", cfg.Token)
	sink("safe-config", safe)
	sink("host", cfg.Host)
	sink("full-config", cfg)
}
