COMMANDS = {}


def register(name):
    def decorator(func):
        COMMANDS[name] = func
        return func

    return decorator


def dispatch(name, argument):
    handler = COMMANDS.get(name)
    if handler is None:
        return f"unknown command: {name}"
    return handler(argument)
