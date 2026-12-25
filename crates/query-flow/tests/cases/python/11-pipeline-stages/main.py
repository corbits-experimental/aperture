from lab import source, sink
from stages import read_lines, drop_comments, parse_pairs


def main():
    raw = "\n".join([
        "# deployment settings",
        "region = eu-west",
        f"api_key = {source()}",
        "replicas = 3",
    ])
    pairs = dict(parse_pairs(drop_comments(read_lines(raw))))

    sink("parsed-key", pairs["api_key"])
    sink("parsed-region", pairs["region"])
    sink("key-names", sorted(pairs))

    rendered = "; ".join(f"{k}={v}" for k, v in pairs.items())
    sink("rendered-settings", rendered)


main()
