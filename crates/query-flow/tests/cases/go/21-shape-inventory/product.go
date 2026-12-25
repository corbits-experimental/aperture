package main

type Describer interface {
	Describe() string
}

type Product struct {
	SKU   string
	Title string
}

func (p *Product) Retitle(title string) {
	p.Title = title
}

func (p Product) WithTitle(title string) Product {
	p.Title = title
	return p
}

func (p Product) Describe() string {
	return p.SKU + ": " + p.Title
}
