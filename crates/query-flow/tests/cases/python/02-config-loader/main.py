import json
import os
import tempfile

from lab import source, sink

DEFAULTS = {"host": "localhost", "port": 8080, "token": "", "banner": "ready"}


def write_config(directory, token):
    path = os.path.join(directory, "service.json")
    with open(path, "w") as fh:
        json.dump({"token": token, "port": 9000}, fh)
    return path


def load_config(path):
    settings = dict(DEFAULTS)
    with open(path) as fh:
        settings.update(json.load(fh))
    return settings


def main():
    with tempfile.TemporaryDirectory() as tmp:
        config = load_config(write_config(tmp, source()))
    sink("auth-header", "Bearer " + config["token"])
    sink("listen-address", f"{config['host']}:{config['port']}")
    sink("startup-banner", config["banner"])
    public = {k: v for k, v in config.items() if k != "token"}
    sink("public-dump", json.dumps(public))


main()
