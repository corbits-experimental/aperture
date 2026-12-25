from lab import source, sink
from registry import register, dispatch
import handlers


def main():
    message = source()
    sink("echo-result", dispatch("echo", message))
    sink("shout-result", dispatch("shout", message))
    sink("count-result", dispatch("count", message))
    sink("help-result", dispatch("help", message))


main()
