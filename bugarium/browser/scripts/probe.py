"""Headless Rune smoke test. Patch an isolated copy of the catalog browser."""

import hashlib
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import time

root = Path(__file__).resolve().parents[1]
with tempfile.TemporaryDirectory(prefix="probe-", dir=root / ".deps") as tmp:
    app = Path(tmp)
    for name in ("Cargo.toml", "Cargo.lock", "rune.toml", ".gitignore"):
        shutil.copy(root / name, app / name)
    for name in ("src", "scripts", "art"):
        shutil.copytree(root / name, app / name)
    subprocess.run(["git", "init", "-q"], cwd=app, check=True)
    source = app / "src/main.rs"
    output = root / ".deps/probe.png"
    output.unlink(missing_ok=True)
    env = dict(
        os.environ,
        BUGARIUM_DB=str(root.parent / "bugarium.sqlite"),
        BUGARIUM_PORT="18749",
    )
    if (root / ".deps/dx").exists():
        env["RUNE_DX"] = str(root / ".deps/dx")
    runner = subprocess.Popen(
        ["./scripts/hot", "--snap-on-patch", str(output)],
        cwd=app,
        env=env,
        start_new_session=True,
    )

    def frame(before=None):
        deadline = time.monotonic() + (220 if before is None else 60)
        while time.monotonic() < deadline:
            if runner.poll() is not None:
                raise RuntimeError("Rune runner exited")
            if output.exists():
                data = output.read_bytes()
                digest = hashlib.sha256(data).hexdigest()
                tree = output.with_suffix(".json")
                contents = tree.read_text() if tree.exists() else ""
                expected = "LIVE PROBE" if before else "Repositories"
                if (
                    data[-8:-4] == b"IEND"
                    and digest != before
                    and expected in contents
                    and "Tags" in contents
                ):
                    return digest
            time.sleep(0.25)
        raise TimeoutError("No changed PNG from Rune")

    try:
        initial = frame()
        print("First frame", initial, flush=True)
        source.write_text(
            source.read_text().replace('Some(false), "Repositories"', 'Some(false), "LIVE PROBE"')
        )
        print("Changed frame", frame(initial), flush=True)
    finally:
        if runner.poll() is None:
            os.killpg(runner.pid, signal.SIGTERM)
            runner.wait(timeout=25)
