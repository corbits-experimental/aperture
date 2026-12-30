# /// script
# dependencies = ["pillow"]
# ///
"""Rebuild the unbundled Dock icon from Bugarium.icon with uv run scripts/icon.py."""
from pathlib import Path
from subprocess import run
from tempfile import TemporaryDirectory

from PIL import Image, ImageFilter

art = Path(__file__).resolve().parents[1] / "art"
renderer = Path("/Applications/Xcode.app/Contents/Applications/Icon Composer.app/Contents/Executables/ictool")

with TemporaryDirectory() as tmp:
    root = Path(tmp)
    render = root / "render.png"
    run([renderer, art / "Bugarium.icon", "--export-image", "--platform", "macOS",
         "--rendition", "Default", "--width", "1024", "--height", "1024",
         "--scale", "1", "--output-file", render], check=True)
    # Optical adjustment for the light frame beside solid macOS Dock icons.
    width = 832
    inset = (1024 - width) // 2
    face = Image.open(render).convert("RGBA").resize((width, width), Image.Resampling.LANCZOS)
    canvas = Image.new("RGBA", (1024, 1024))
    shadow = face.getchannel("A").point(lambda a: round(a * 0.24))
    canvas.paste((0, 0, 0, 255), (inset, inset + 10), shadow)
    canvas = canvas.filter(ImageFilter.GaussianBlur(11))
    canvas.alpha_composite(face, (inset, inset))
    icons = root / "Bugarium.iconset"
    icons.mkdir()
    for size in (16, 32, 128, 256, 512):
        for scale, suffix in ((1, ""), (2, "@2x")):
            image = canvas.resize((size * scale,) * 2, Image.Resampling.LANCZOS)
            image.save(icons / f"icon_{size}x{size}{suffix}.png")

    output = root / "Bugarium.icns"
    check = root / "check.iconset"
    run(["iconutil", "-c", "icns", icons, "-o", output], check=True)
    run(["iconutil", "-c", "iconset", output, "-o", check], check=True)
    for path in icons.glob("*.png"):
        alpha = Image.open(check / path.name).convert("RGBA").getchannel("A")
        n = alpha.width - 1
        if any(alpha.getpixel(p) for p in ((0, 0), (0, n), (n, 0), (n, n))):
            raise ValueError(f"Opaque corner in {path.name}")
    canvas.save(art / "Bugarium.png")
    (art / output.name).write_bytes(output.read_bytes())
