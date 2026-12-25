class TextExporter:
    def export(self, record):
        return "\n".join(f"{key}: {value}" for key, value in record.items())


class SummaryExporter:
    def export(self, record):
        return f"{record['id']} scored {record['score']}"


class RowExporter:
    def export(self, record):
        return ",".join(str(value) for value in record.values())


EXPORTERS = {"text": TextExporter, "summary": SummaryExporter, "row": RowExporter}


def get_exporter(kind):
    return EXPORTERS.get(kind, SummaryExporter)()
