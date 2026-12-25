def clean_email(raw):
    value = raw.strip().lower()
    if "@" not in value:
        raise ValueError("invalid email")
    return value


def clean_age(raw):
    age = int(raw)
    return age if 0 < age < 130 else None
