#!/usr/bin/env python3
"""Make the pictures on the GitHub page, into docs/media.

The app's own drawing code plays each scene with made-up readings
(crates/native/src/showcase.rs) and saves every window with a list of where it
goes; this puts them together. Needs ImageMagick (`magick`).

    python3 scripts/showcase.py              everything
    python3 scripts/showcase.py drag,edges   only those
"""

import os
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "media"
# Pixels for each point in the windows as drawn.
SHARP = 2
FLAT = "#14161d"
BACKDROP = "gradient:#343b52-#12141c"
FONT = "/System/Library/Fonts/Helvetica.ttc"
STILLS = ["hero", "top"]


def magick(*args):
    subprocess.run(["magick", *map(str, args)], check=True)


class Windows:
    """The drawn windows at one scale, rounded and given a shadow."""

    def __init__(self, raw, scale):
        self.raw = raw
        # Pixels for each point in what is being put together.
        self.scale = scale
        self.made = {}

    def get(self, name):
        if name not in self.made:
            width, height = map(int, name.split("_")[1].split("x"))
            out_w, out_h = (round(n * self.scale / SHARP) for n in (width, height))
            radius = round(20 * self.scale)
            stem = f"{name}@{self.scale}"
            rounded = self.raw / f"{stem}-round.png"
            magick(
                "-size", f"{width}x{height}", "-depth", "8", f"rgba:{self.raw / name}.rgba",
                "-resize", f"{out_w}x{out_h}!",
                "(", "-size", f"{out_w}x{out_h}", "xc:none", "-fill", "white",
                "-draw", f"roundrectangle 0,0 {out_w - 1},{out_h - 1} {radius},{radius}", ")",
                "-compose", "DstIn", "-composite", rounded,
            )
            shadow = self.raw / f"{stem}-shadow.png"
            sigma = max(1, round(7 * self.scale))
            magick(rounded, "-background", "black", "-shadow", f"55x{sigma}+0+0", shadow)
            self.made[name] = (rounded, shadow, sigma)
        return self.made[name]


def read(raw, name):
    """The canvas line, then each frame's time and layers."""
    lines = (raw / f"{name}.frames").read_text().splitlines()
    _, width, height, percent = lines[0].split(" ")
    frames = []
    for line in lines[1:]:
        if line.startswith("F "):
            frames.append((int(line[2:]), []))
        else:
            frames[-1][1].append(line)
    return float(width), float(height), int(percent), frames


def picture(windows, width, height, layers, backdrop, out):
    """Put one frame together."""
    k = windows.scale
    px = lambda n: round(float(n) * k)
    args = ["-size", f"{px(width)}x{px(height)}", backdrop]
    for layer in layers:
        kind, rest = layer.split(" ", 1)
        if kind == "W":
            name, x, y = rest.split(" ")
            rounded, shadow, sigma = windows.get(name)
            x, y = px(x), px(y)
            args += [
                "(", shadow, ")", "-geometry", f"{x - 2 * sigma:+}{y - 2 * sigma + px(5):+}",
                "-composite", "(", rounded, ")", "-geometry", f"{x:+}{y:+}", "-composite",
            ]
        elif kind == "B":
            x, y, r, colour = rest.split(" ")
            args += [
                "-stroke", "none", "-fill", colour,
                "-draw", f"circle {px(x)},{px(y)} {px(x) + px(r)},{px(y)}",
            ]
        elif kind == "R":
            x, y, w, h = map(float, rest.split(" "))
            left, top, right, foot = px(x), px(y), px(x + w), px(y + h)
            args += [
                "-stroke", "#565d70", "-strokewidth", str(max(1, px(1))), "-fill", "#2b303d",
                "-draw", f"roundrectangle {left},{top} {right},{foot} {px(12)},{px(12)}",
                "-stroke", "none", "-fill", "#3a4050",
                "-draw", f"roundrectangle {left},{top} {right},{top + px(34)} {px(12)},{px(12)}",
            ]
            for n in range(3):
                cx = left + px(20 + 18 * n)
                args += ["-fill", "#767e93", "-draw",
                         f"circle {cx},{top + px(17)} {cx + px(5)},{top + px(17)}"]
            for n in range(9):
                line = top + px(64 + 36 * n)
                long = left + (right - left - px(48)) * (0.9 if n % 3 else 0.55)
                args += ["-fill", "#3f4657", "-draw",
                         f"roundrectangle {left + px(24)},{line} {long:.0f},{line + px(12)} {px(6)},{px(6)}"]
        elif kind == "K":
            x, y, *keys = rest.split(" ")
            args += keycaps(keys, px(x), px(y), px)
        elif kind == "P":
            x, y, pressed = rest.split(" ")
            args += pointer(px(x), px(y), pressed == "1", px)
    magick(*args, out)


def keycaps(keys, middle, y, px):
    """The keys being pressed, big, centred on `middle`."""
    wide = [px(34 + 13 * len(key)) for key in keys]
    x = middle - (sum(wide) + px(10) * (len(keys) - 1)) // 2
    args = []
    for key, w in zip(keys, wide):
        args += [
            "-fill", "#eef0f7", "-stroke", "#8a90a4", "-strokewidth", str(max(1, px(2))),
            "-draw", f"roundrectangle {x},{y} {x + w},{y + px(56)} {px(10)},{px(10)}",
            "-stroke", "none", "-fill", "#1a1d26", "-font", FONT, "-pointsize", str(px(22)),
            "-gravity", "NorthWest", "-annotate",
            f"+{x + px(17)}+{y + px(17)}", key,
        ]
        x += w + px(10)
    return args


def pointer(x, y, pressed, px):
    """An arrow, with a ring round its tip while the button is down."""
    args = []
    if pressed:
        args += [
            "-fill", "rgba(255,255,255,0.35)", "-stroke", "white",
            "-strokewidth", str(max(1, px(2))), "-draw", f"circle {x},{y} {x + px(15)},{y}",
        ]
    shape = [(0, 0), (0, 21), (5, 16), (9, 25), (13, 23), (9, 15), (15, 15)]
    points = " ".join(f"{x + px(a)},{y + px(b)}" for a, b in shape)
    return args + [
        "-fill", "white", "-stroke", "#101218", "-strokewidth", str(max(1, px(1.4))),
        "-draw", f"polygon {points}",
    ]


def animation(raw, work, name):
    width, height, percent, frames = read(raw, name)
    windows = Windows(raw, SHARP * percent / 100)
    # A frame that looks like the one before it just lasts longer.
    merged = []
    for ms, layers in frames:
        if merged and merged[-1][1] == layers:
            merged[-1][0] += ms
        else:
            merged.append([ms, layers])
    for _, layers in merged:
        for layer in layers:
            if layer.startswith("W "):
                windows.get(layer.split(" ")[1])
    pictures = [work / f"{name}-{n:04}.png" for n in range(len(merged))]
    with ThreadPoolExecutor(8) as pool:
        list(pool.map(
            lambda job: picture(windows, width, height, job[0][1], f"xc:{FLAT}", job[1]),
            zip(merged, pictures),
        ))
    # No dithering and no near-enough matching: either one leaves faint ghosts
    # of where a window was.
    args = ["+dither"]
    for (ms, _), made in zip(merged, pictures):
        args += ["-delay", str(max(2, round(ms / 10))), made]
    magick(*args, "-loop", "0", "-layers", "OptimizeFrame",
           "-layers", "OptimizeTransparency", OUT / f"{name}.gif")


def still(raw, name):
    width, height, percent, frames = read(raw, name)
    windows = Windows(raw, SHARP * percent / 100)
    picture(windows, width, height, frames[0][1], BACKDROP, OUT / f"{name}.png")


def themes(raw, name_of_list, across, gap=12):
    """Each theme in a list as a strip with its name under it, `across` to a row."""
    listed = [line.split(" ", 1) for line in (raw / f"{name_of_list}.list").read_text().splitlines()]
    k = 1.5
    windows = Windows(raw, k)
    px = lambda n: round(n * k)
    wide, tall, label = 96, 560, 30
    rows = (len(listed) + across - 1) // across
    width = 24 * 2 + across * wide + (across - 1) * gap
    height = 24 * 2 + rows * (tall + label) + (rows - 1) * gap
    args = ["-size", f"{px(width)}x{px(height)}", f"xc:{FLAT}"]
    for n, (name, title) in enumerate(listed):
        x = 24 + (n % across) * (wide + gap)
        y = 24 + (n // across) * (tall + label + gap)
        rounded, shadow, sigma = windows.get(name)
        args += [
            "(", shadow, ")", "-geometry", f"+{px(x) - 2 * sigma}+{px(y) - 2 * sigma + px(5)}",
            "-composite", "(", rounded, ")", "-geometry", f"+{px(x)}+{px(y)}", "-composite",
        ]
        text_width = subprocess.run(
            ["magick", "-font", FONT, "-pointsize", str(px(14)), f"label:{title}",
             "-format", "%w", "info:"],
            check=True, capture_output=True, text=True,
        ).stdout
        args += [
            "-stroke", "none", "-fill", "#e7e9f2", "-font", FONT, "-pointsize", str(px(14)),
            "-gravity", "NorthWest", "-annotate",
            f"+{px(x) + (px(wide) - int(text_width)) // 2}+{px(y + tall + 8)}", title,
        ]
    magick(*args, OUT / f"{name_of_list}.png")


def main():
    only = sys.argv[1] if len(sys.argv) > 1 else ""
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as folder:
        raw = Path(folder)
        env = dict(os.environ, EDGEMON_SHOWCASE=str(raw), EDGEMON_ONLY=only)
        env["PATH"] = f"{Path.home() / '.cargo' / 'bin'}{os.pathsep}{env['PATH']}"
        subprocess.run(
            ["cargo", "test", "--release", "-p", "edgemon-native", "showcase"],
            cwd=ROOT, env=env, check=True,
        )
        for made in sorted(raw.glob("*.frames")):
            if made.stem in STILLS:
                still(raw, made.stem)
            else:
                print(f"joining {made.stem}", flush=True)
                animation(raw, raw, made.stem)
        if (raw / "themes.list").exists():
            themes(raw, "themes", 8)
            themes(raw, "editors", 6, gap=36)

    total = 0
    for made in sorted(OUT.iterdir()):
        total += made.stat().st_size
        print(f"{made.relative_to(ROOT)}  {made.stat().st_size // 1024} KB")
    print(f"together {total // 1024} KB")


if __name__ == "__main__":
    main()
