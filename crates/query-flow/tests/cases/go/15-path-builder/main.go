package main

import (
	"log"
	"os"
	"path/filepath"
)

func main() {
	root, err := os.MkdirTemp("", "uploads")
	if err != nil {
		log.Fatal(err)
	}
	defer os.RemoveAll(root)

	upload := source() + ".txt"
	target := destination(root, upload)
	if err := os.WriteFile(target, []byte("uploaded as "+upload+"\n"), 0o600); err != nil {
		log.Fatal(err)
	}
	content, err := os.ReadFile(target)
	if err != nil {
		log.Fatal(err)
	}

	sink("base-name", filepath.Base(target))
	sink("directory", filepath.Dir(target))
	sink("extension", filepath.Ext(target))
	sink("content", string(content))
}
