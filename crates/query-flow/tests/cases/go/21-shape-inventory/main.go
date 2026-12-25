package main

func main() {
	label := source()

	book := Product{SKU: "B-1", Title: "Field Guide"}
	lamp := Product{SKU: "L-7", Title: "Desk Lamp"}

	book.Retitle(label)
	lamp.WithTitle(label)

	inventory := []Describer{book, lamp}

	sink("book", inventory[0].Describe())
	sink("lamp", inventory[1].Describe())
	sink("lamp-copy", lamp.WithTitle(label).Title)
	sink("book-sku", book.SKU)
}
