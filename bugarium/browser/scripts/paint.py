# /// script
# dependencies = ["pillow", "numpy"]
# ///
"""uv run scripts/paint.py. Requires librsvg. Bake one texture per moving part."""
import io
import subprocess
import xml.etree.ElementTree as ET
from pathlib import Path
from zlib import crc32

import numpy as np
from PIL import Image, ImageFilter

art = Path(__file__).resolve().parents[1] / "art"
dest = art / "paint"
dest.mkdir(exist_ok=True)


def render(root):
    data = subprocess.check_output(["rsvg-convert", "-w", "768"], input=ET.tostring(root))
    return Image.open(io.BytesIO(data)).convert("RGBA")


def paint(src):
    base = ET.parse(src).getroot()
    wash = ET.parse(src).getroot()
    for group, keep in [(base, False), (wash, True)]:
        for node in list(group):
            if not node.tag.endswith("defs") and (node.get("class") == "wash") != keep:
                group.remove(node)
    ink = render(base)
    light = render(wash).convert("RGBa").filter(ImageFilter.GaussianBlur(10)).convert("RGBA")
    light.putalpha(light.getchannel("A").point(lambda a: a * .64))
    frame = Image.alpha_composite(ink, light)
    frame.putalpha(ink.getchannel("A"))
    w, h = frame.size
    rnd = np.random.default_rng(crc32(src.stem.encode()))

    def field(n):
        noise = rnd.normal(size=(round(h*n/w), n)).astype("float32")
        return np.asarray(Image.fromarray(noise).resize((w, h), Image.Resampling.BICUBIC))

    # A little unevenness in the ink edge; the pigment varies on a larger scale.
    y, x = np.indices((h, w))
    x = np.clip(np.rint(x + field(24)*1.8 + field(116)*.55).astype(int), 0, w-1)
    y = np.clip(np.rint(y + field(24)*1.8 + field(116)*.55).astype(int), 0, h-1)
    pixels = np.array(frame)[y, x].astype(float)
    pixels[:, :, :3] += (field(8)*3.1 + field(54)*1.7 + field(300)*4)[:, :, None]
    frame = Image.fromarray(pixels.clip(0, 255).astype("uint8")).convert("RGBa")
    frame = frame.filter(ImageFilter.GaussianBlur(1.45))
    frame = frame.resize((256, round(h/3)), Image.Resampling.LANCZOS).convert("RGBA")
    (dest / (src.stem + ".rgba")).write_bytes(frame.tobytes())


# Recolor TheSVG's GitHub silhouette (https://thesvg.org/icons/github/mono.svg).
mark = render(ET.parse(art.parent / "src/github.svg").getroot())
alpha = mark.getchannel("A").resize((64, 64), Image.Resampling.LANCZOS)
y, x = np.indices((64, 64))
ratio = ((x + y) / 126)[..., None]
rgb = (1 - ratio) * [0, 184, 220] + ratio * [180, 52, 248]
(dest / "github.rgba").write_bytes(np.dstack((rgb, alpha)).astype("uint8").tobytes())

for path in sorted(art.glob("*.svg")):
    paint(path)
