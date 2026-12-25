package main

import "path/filepath"

func destination(root, name string) string {
	clean := filepath.Base(filepath.Clean(name))
	return filepath.Join(root, clean)
}
