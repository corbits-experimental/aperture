from registry import register, COMMANDS


@register("echo")
def echo(text):
    return text


@register("shout")
def shout(text):
    return text.upper() + "!"


@register("count")
def count(text):
    return f"{len(text.split())} word(s)"


@register("help")
def help_command(_):
    return "available: " + ", ".join(sorted(COMMANDS))
