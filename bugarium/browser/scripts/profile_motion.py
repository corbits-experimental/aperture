"""Replay common Bugarium interactions and report Rune CPU frame times in ms."""
import argparse
import json
import math
import os
import re
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def tap(t, x, y):
    return dict(type="tap", t=t, x=x, y=y)


def scroll(t):
    return [dict(type="wheel", t=t + i / 60, x=455, y=448, dy=-14) for i in range(36)]


def scenarios():
    search = [tap(0.1, 680, 380)]
    detail = search + [tap(1, 350, 125)]
    sweep = [
        dict(type="move", t=(i + 1) / 120, x=540 + 414 * math.cos(i * .04),
             y=320 + 210 * math.sin(i * .07))
        for i in range(216)
    ]
    typing = [dict(type="type", t=1 + i * .13, text=c) for i, c in enumerate("revert")]
    cases = {
        "idle": ([], 1),
        "light": (sweep, 1.9),
        "dark": (sweep, 1.9),
        "search": (search, .97),
        "scroll": (search + scroll(1), 1.8),
        "type": (search + typing, 2),
        "detail": (detail + scroll(2), 3),
        "shoo": (detail + [dict(type="move", x=907, y=55, t=2.1)], 3),
        "visit": ([], 10.1),
        "sustained": ([dict(e, t=e["t"] + 1.8*k) for k in range(10) for e in sweep], 18),
    }
    # Exercise both directions, including virtual row creation well outside the first viewport.
    def churn(x):
        return [dict(type="wheel", t=2+i/120, x=x, y=320,
                     dy=-38 if i < 120 else 38) for i in range(240)]

    resize = [dict(type="resize", t=2, dw=-400, dh=-240, dur=.85),
              dict(type="resize", t=2.9, dw=660, dh=360, dur=1.15)]
    drag = [dict(type="down", t=2, x=322, y=302)]
    drag += [dict(type="move", t=2+i/120, x=322+150*math.sin(i/42), y=302)
             for i in range(1, 241)]
    drag.append(dict(type="up", t=4.02, x=300, y=302))
    repos = search + [tap(1, 220, 32)]
    tags = search + [tap(1, 333, 32)]
    for name, base in [("home", []), ("cases", search), ("repos", repos),
                       ("tags", tags), ("split", detail)]:
        cases[name+"-resize"] = (base + resize, 4.3)
        if name != "home":
            cases[name+"-scroll"] = (base + churn(145 if name=="split" else 455), 4.3)
    for name, base in [("repos", repos), ("tags", tags)]:
        cases[name+"-filter"] = (base + [dict(e, t=e["t"]+.9) for e in typing], 3)
        cases[name+"-pick"] = (base + [tap(2, 204, 87)], 3)
    cases.update({
        "body-scroll": (detail + churn(690), 4.3),
        "divider": (detail + drag, 4.3),
        "collapse": (detail + [tap(2, 349, 106), tap(2.8, 36, 106)], 3.7),
        "switch": (detail + [tap(2+i*.25, 140, 104+90*i) for i in range(6)], 4),
        "keyboard": (detail + [dict(type="key", name="Down" if i < 30 else "Up",
                                    t=2+i/15) for i in range(48)], 5.5),
        "cases-deep": (search + [dict(e, dy=e["dy"]*9) for e in churn(455)], 4.3),
        "split-deep": (detail + [dict(e, dy=e["dy"]*12) for e in churn(145)], 4.3),
        "tags-deep": (tags + [dict(e, dy=e["dy"]*2) for e in churn(455)], 4.3),
        "gallery": (churn(310), 4.3),
        "tags-mixed": (tags + sorted(resize + churn(455), key=lambda e:e["t"]), 4.3),
    })
    return cases


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="built Bugarium executable")
    parser.add_argument("--fps", type=int, choices=(60, 120), default=60)
    parser.add_argument("--lists", action="store_true", help="only list and resize scenarios")
    parser.add_argument("--dark", action="store_true", help="use dark mode throughout")
    args = parser.parse_args()
    print("replay          first    p50    p95    p99   over budget (excludes first frame)")
    with tempfile.TemporaryDirectory() as directory:
        script = Path(directory) / "input.json"
        for name, (events, end) in scenarios().items():
            if args.lists and "-" not in name and name not in ("divider", "collapse", "switch", "gallery", "keyboard"):
                continue
            gallery = name == "gallery"
            script.write_text(json.dumps(events))
            result = subprocess.run([
                args.binary.resolve(), *(["--playground=Terrarium/Meet the bugs"] if gallery else []),
                "--size", "720x400" if gallery else "1080x760", "--scale", "2",
                "--theme", "dark" if args.dark or name == "dark" else "light", "--fps", str(args.fps),
                "--script", script, "--at", str(end), "--snap", script.with_suffix(".png"),
            ], cwd=ROOT, env=dict(os.environ, BUGARIUM_SETTINGS_DIR=directory),
                text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            times = re.search(
                r"first frame ([\d.]+).*?p50 ([\d.]+) p95 ([\d.]+).*?"
                r"p99 ([\d.]+).*?over budget (\d+ of \d+)", result.stdout, re.S)
            if result.returncode or not times:
                raise SystemExit(result.stdout)
            print(f"{name:13}", *(f"{float(t):6.2f}" for t in times.groups()[:4]),
                  " ", times[5], flush=True)


if __name__ == "__main__":
    main()