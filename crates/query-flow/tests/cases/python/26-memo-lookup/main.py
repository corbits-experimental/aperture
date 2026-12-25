
from lab import source, sink
from catalog import Catalog, normalise


def main():
    catalog = Catalog({"Lamp": source(), "Desk": "Oak, 120cm"})

    sink("lamp-description", normalise(catalog.describe("LAMP")))
    sink("desk-description", normalise(catalog.describe("desk")))
    sink("chair-description", catalog.describe("chair"))

    catalog.entries["Lamp"] = "discontinued"
    sink("lamp-after-update", catalog.describe("lamp"))


main()
