from lab import source, sink


class Importer:
    def __init__(self):
        self.current = None
        self.last_failed = None
        self.log = []

    def run(self, record):
        self.current = record
        try:
            if "name" not in record:
                raise KeyError("name")
            self.log.append(f"imported {record['name']}")
        except KeyError as missing:
            self.last_failed = record
            self.log.append(f"missing field {missing}")
        finally:
            self.current = None


def main():
    importer = Importer()
    importer.run({"email": source()})
    importer.run({"name": "Sam"})

    sink("failed-record", importer.last_failed)
    sink("current-record", str(importer.current))
    sink("import-log", importer.log)


main()
