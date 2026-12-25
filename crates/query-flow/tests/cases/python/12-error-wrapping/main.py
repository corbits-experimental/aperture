from lab import source, sink


class ValidationError(Exception):
    def __init__(self, field, value):
        super().__init__(f"bad value for {field}")
        self.field = field
        self.value = value


def parse_quantity(raw):
    try:
        return int(raw)
    except ValueError:
        raise ValidationError("quantity", raw) from None


def main():
    submitted = source()
    try:
        quantity = parse_quantity(submitted)
    except ValidationError as err:
        sink("error-message", str(err))
        sink("error-field", err.field)
        sink("error-value", err.value)
        note = f"could not read {err.value!r}"
        quantity = 1
    sink("order-line", f"{quantity} x widget; {note}")


main()
