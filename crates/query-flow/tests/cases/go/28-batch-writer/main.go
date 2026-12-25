package main

import (
	"io"
	"strings"
)

type BatchWriter struct {
	out     io.Writer
	pending []string
	size    int
}

func (b *BatchWriter) Add(record string) {
	b.pending = append(b.pending, record)
	if len(b.pending) >= b.size {
		b.Flush()
	}
}

func (b *BatchWriter) Flush() {
	if len(b.pending) == 0 {
		return
	}
	io.WriteString(b.out, strings.Join(b.pending, ",")+"\n")
	b.pending = b.pending[:0]
}

func main() {
	var primary, mirror strings.Builder
	w := &BatchWriter{out: &primary, size: 2}

	w.Add("start")
	w.Add(source())
	w.out = &mirror
	w.Add("heartbeat")
	w.Add("stop")
	w.Flush()

	sink("primary", primary.String())
	sink("mirror", mirror.String())
	sink("pending", w.pending)
	firstBatch, _, _ := strings.Cut(primary.String(), "\n")
	sink("first-batch", firstBatch)
}
