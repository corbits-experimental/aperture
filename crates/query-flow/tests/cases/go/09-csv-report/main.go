package main

import (
	"fmt"
	"strings"
)

func main() {
	raw := "widget,4,warehouse-a\n" + source() + ",9,warehouse-b\ngadget,1,warehouse-a"
	rows := parseRows(raw)
	sortByQuantity(rows)

	var names strings.Builder
	var sites strings.Builder
	for _, r := range rows {
		names.WriteString(r.Name)
		names.WriteByte(';')
		sites.WriteString(r.Site)
		sites.WriteByte(';')
	}

	sink("names", names.String())
	sink("sites", sites.String())
	sink("top-row", fmt.Sprint(rows[0]))
	sink("bottom-row", fmt.Sprint(rows[len(rows)-1]))
}
