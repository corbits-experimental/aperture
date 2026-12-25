from lab import source, sink

ALLOWED_THEMES = {"light", "dark", "solarized"}


def pick_theme(requested):
    if requested in ALLOWED_THEMES:
        return requested
    return "light"


def sanitise_nickname(nickname):
    if not nickname.isprintable():
        nickname = "guest"
    return nickname


def main():
    supplied = source()
    theme = pick_theme(supplied)
    nickname = sanitise_nickname(supplied)
    is_admin = supplied == "admin"

    sink("theme-css", f"/static/{theme}.css")
    sink("nickname-badge", "@" + nickname)
    sink("admin-flag", f"admin={is_admin}")
    sink("echo-debug", {"requested": supplied, "applied": theme})


main()
