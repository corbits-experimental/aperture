import os.path
import tempfile
from pathlib import Path

from lab import source, sink


def main():
    requested = source() + ".txt"
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        target = root / "uploads" / requested
        target.parent.mkdir()
        target.touch()

        sink("target-path", str(target))
        sink("parent-dir", str(target.parent))
        listing = sorted(os.listdir(root / "uploads"))
        sink("directory-listing", listing)

    stem, extension = os.path.splitext(requested)
    sink("extension-only", extension)


main()
