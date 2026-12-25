def read_lines(text):
    for line in text.splitlines():
        yield line.strip()


def drop_comments(lines):
    return (line for line in lines if line and not line.startswith("#"))


def parse_pairs(lines):
    for line in lines:
        key, _, value = line.partition("=")
        yield key.strip(), value.strip()
