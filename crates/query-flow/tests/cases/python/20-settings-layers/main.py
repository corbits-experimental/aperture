from collections import ChainMap

from lab import source, sink


def main():
    defaults = {"editor": "vi", "signature": "-- sent from the CLI", "color": "auto"}
    user_file = {"signature": "Best, Robin"}
    environment = {"editor": source()}

    settings = ChainMap(environment, user_file, defaults)
    sink("editor-command", [settings["editor"], "--wait"])
    sink("signature-line", settings["signature"])

    overrides = settings.new_child({"editor": "nano"})
    sink("override-editor", overrides["editor"])

    flattened = dict(settings)
    sink("flattened", flattened)


main()
