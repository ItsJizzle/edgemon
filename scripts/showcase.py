#!/usr/bin/env python3
"""Make the pictures on the GitHub page, into docs/media.

The app's own drawing code makes each window with made-up readings
(crates/native/src/showcase.rs); this puts them on a plain backdrop. Needs
ImageMagick (`magick`). Run from anywhere: python3 scripts/showcase.py
"""

import os
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "media"
# Pixels for each point in the windows as drawn.
SHARP = 2
RADIUS = 20 * SHARP
GAP = 8 * SHARP
PAD = 24 * SHARP
STRIP = 96 * SHARP
PAGE = 320 * SHARP
BACKDROP = "gradient:#343b52-#12141c"
FLAT = "#14161d"
FONT = "/System/Library/Fonts/Helvetica.ttc"


def magick(*args):
    subprocess.run(["magick", *map(str, args)], check=True)


class Windows:
    """The drawn windows, rounded and given a shadow when first wanted."""

    def __init__(self, raw):
        self.raw = raw
        self.made = {}

    def get(self, name):
        if name not in self.made:
            source = self.raw / f"{name}-tiny-skia.png"
            size = subprocess.run(
                ["magick", "identify", "-format", "%w %h", str(source)],
                check=True, capture_output=True, text=True,
            ).stdout.split()
            width, height = map(int, size)
            rounded = self.raw / f"{name}-round.png"
            magick(
                source,
                "(", "-size", f"{width}x{height}", "xc:none", "-fill", "white",
                "-draw", f"roundrectangle 0,0 {width - 1},{height - 1} {RADIUS},{RADIUS}", ")",
                "-compose", "DstIn", "-composite", rounded,
            )
            shadow = self.raw / f"{name}-shadow.png"
            magick(rounded, "-background", "black", "-shadow", "55x14+0+0", shadow)
            self.made[name] = (rounded, shadow, width, height)
        return self.made[name]


def place(windows, name, x, y):
    """The arguments that put a window at x, y with its shadow."""
    rounded, shadow, _, _ = windows.get(name)
    # The shadow is bigger than the window by twice its spread on every side.
    spread = 28
    return [
        "(", shadow, ")", "-geometry", f"+{x - spread}+{y - spread + 10}", "-composite",
        "(", rounded, ")", "-geometry", f"+{x}+{y}", "-composite",
    ]


def read_frames(raw, name):
    for line in (raw / f"{name}.frames").read_text().splitlines():
        strip, page, click, ms = line.split()
        page = None if page == "-" else (page.split(":")[0], float(page.split(":")[1]))
        click = None if click == "-" else tuple(map(float, click.split(":")))
        yield strip, page, click, int(ms)


def beside(windows, frame, out, backdrop=BACKDROP, strip_tall=873):
    """A docked strip on the right with its menu page next to it."""
    strip, page, click, _ = frame
    width = PAD + PAGE + GAP + STRIP + PAD
    height = PAD + strip_tall * SHARP + PAD
    strip_x, bottom = width - PAD - STRIP, height - PAD
    args = ["-size", f"{width}x{height}", backdrop, *place(windows, strip, strip_x, PAD)]
    if page:
        name, end = page
        tall = windows.get(name)[3]
        args += place(windows, name, strip_x - GAP - PAGE, bottom - int(end * SHARP) - tall)
    if click:
        x = strip_x + STRIP - int(click[0] * SHARP)
        y = bottom - int(click[1] * SHARP)
        args += [
            "-fill", "rgba(255,255,255,0.30)", "-stroke", "rgba(255,255,255,0.9)",
            "-strokewidth", "3", "-draw", f"circle {x},{y} {x + 26},{y}",
        ]
    magick(*args, out)


def gif(frames, out, shrink="50%"):
    """`frames` is a list of (picture, milliseconds)."""
    args = []
    for picture, ms in frames:
        args += ["-delay", str(max(2, round(ms / 10))), picture]
    magick(*args, "-resize", shrink, "-loop", "0", "-layers", "OptimizeFrame",
           "-fuzz", "1%", "-layers", "OptimizeTransparency", out)


def themes(windows, raw):
    """Every theme as a strip with its name under it, eight across."""
    listed = [line.split(" ", 1) for line in (raw / "themes.list").read_text().splitlines()]
    across, label = 8, 56
    tall = windows.get(listed[0][0])[3]
    rows = (len(listed) + across - 1) // across
    width = PAD + across * STRIP + (across - 1) * PAD // 2 + PAD
    height = PAD + rows * (tall + label) + (rows - 1) * PAD // 2 + PAD
    args = ["-size", f"{width}x{height}", f"xc:{FLAT}"]
    for n, (name, title) in enumerate(listed):
        x = PAD + (n % across) * (STRIP + PAD // 2)
        y = PAD + (n // across) * (tall + label + PAD // 2)
        args += place(windows, name, x, y)
        args += [
            "-stroke", "none", "-fill", "#e7e9f2", "-font", FONT, "-pointsize", "28",
            "-gravity", "NorthWest", "-annotate",
        ]
        text_width = subprocess.run(
            ["magick", "-font", FONT, "-pointsize", "28", f"label:{title}", "-format", "%w", "info:"],
            check=True, capture_output=True, text=True,
        ).stdout
        args += [f"+{x + (STRIP - int(text_width)) // 2}+{y + tall + 16}", title]
    magick(*args, "-resize", "75%", OUT / "themes.png")


def top(windows):
    _, _, width, height = windows.get("top")
    magick(
        "-size", f"{width + 2 * PAD}x{height + 2 * PAD}", BACKDROP,
        *place(windows, "top", PAD, PAD), "-resize", "75%", OUT / "top.png",
    )


def live(windows, work):
    names = ["arc", "lava", "sakura"]
    tall = windows.get(f"live-{names[0]}-0")[3]
    width = 2 * PAD + len(names) * STRIP + (len(names) - 1) * PAD // 2
    frames = []
    for n in range(60):
        args = ["-size", f"{width}x{tall + 2 * PAD}", f"xc:{FLAT}"]
        for i, name in enumerate(names):
            args += place(windows, f"live-{name}-{n}", PAD + i * (STRIP + PAD // 2), PAD)
        out = work / f"live-{n:02}.png"
        magick(*args, out)
        frames.append((out, 100))
    gif(frames, OUT / "live.gif")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as folder:
        raw = Path(folder)
        env = dict(os.environ, EDGEMON_SHOWCASE=str(raw))
        env["PATH"] = f"{Path.home() / '.cargo' / 'bin'}{os.pathsep}{env['PATH']}"
        subprocess.run(
            ["cargo", "test", "--release", "-p", "edgemon-native", "showcase"],
            cwd=ROOT, env=env, check=True,
        )
        windows = Windows(raw)

        beside(windows, next(read_frames(raw, "hero")), OUT / "hero.png")
        themes(windows, raw)
        top(windows)

        frames = []
        for n, frame in enumerate(read_frames(raw, "menu")):
            out = raw / f"menu-{n:03}.png"
            # Flat: a GIF's few colours speckle a gradient.
            beside(windows, frame, out, f"xc:{FLAT}")
            frames.append((out, frame[3]))
        gif(frames, OUT / "menu.gif")

        live(windows, raw)

    for made in sorted(OUT.iterdir()):
        print(f"{made.relative_to(ROOT)}  {made.stat().st_size // 1024} KB")


if __name__ == "__main__":
    main()
