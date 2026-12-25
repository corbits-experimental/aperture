from lab import source, sink


def parse_header(line):
    name, _, value = line.partition(":")
    return name.strip().lower(), value.strip()


def split_credentials(*parts):
    user, *rest = parts
    return user, rest


def main():
    name, value = parse_header("X-Api-Key: " + source())
    sink("header-value", value)
    sink("header-name", name)

    user, rest = split_credentials("service-account", value, "read-only")
    sink("account-user", user)
    sink("account-rest", rest)


main()
