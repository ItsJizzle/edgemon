"""Draws the EdgeMon icon concepts as SVG. Run: python3 make.py"""
import math

# The standard Mac icon tile: 824 points inside a 1024 canvas.
TILE = 'x="100" y="100" width="824" height="824" rx="186"'
PURPLE, PINK, CYAN = "#a855f7", "#ec4899", "#22d3ee"


def grad(name, a, b, x1, y1, x2, y2):
    return (f'<linearGradient id="{name}" gradientUnits="userSpaceOnUse" x1="{x1}" y1="{y1}" '
            f'x2="{x2}" y2="{y2}"><stop offset="0" stop-color="{a}"/>'
            f'<stop offset="1" stop-color="{b}"/></linearGradient>')


def point(cx, cy, r, degrees):
    a = math.radians(degrees)
    return cx + r * math.cos(a), cy + r * math.sin(a)


def arc(cx, cy, r, start, sweep, stroke, width, opacity=1.0, cap="round"):
    x1, y1 = point(cx, cy, r, start)
    x2, y2 = point(cx, cy, r, start + sweep)
    large = 1 if sweep > 180 else 0
    return (f'<path d="M {x1:.1f} {y1:.1f} A {r} {r} 0 {large} 1 {x2:.1f} {y2:.1f}" fill="none" '
            f'stroke="{stroke}" stroke-width="{width}" stroke-linecap="{cap}" stroke-opacity="{opacity}"/>')


def tile(defs, body, top="#1c1230", bottom="#07040d"):
    defs += grad("bg", top, bottom, 0, 100, 0, 924)
    defs += f'<clipPath id="clip"><rect {TILE}/></clipPath>'
    return ('<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">'
            f'<defs>{defs}</defs><rect {TILE} fill="url(#bg)"/>'
            f'<g clip-path="url(#clip)">{body}</g>'
            '<rect x="102" y="102" width="820" height="820" rx="184" fill="none" stroke="#ffffff" '
            'stroke-opacity="0.09" stroke-width="4"/></svg>')


def gauge():
    """One bold dial, the app's own look."""
    c = 512
    body = arc(c, 530, 250, 135, 270, "#ffffff", 92, 0.09)
    body += arc(c, 530, 250, 135, 198, "url(#g)", 136, 0.18)
    body += arc(c, 530, 250, 135, 198, "url(#g)", 92)
    x, y = point(c, 530, 250, 333)
    body += f'<circle cx="{x:.1f}" cy="{y:.1f}" r="26" fill="#ffffff"/>'
    return tile(grad("g", PURPLE, PINK, 260, 700, 780, 300), body)


def docked():
    """A dial pushing in from the right edge: docked to the side."""
    body = ('<rect x="772" y="100" width="152" height="824" fill="url(#g)"/>')
    for r, sweep, width in [(330, 150, 74), (216, 112, 74), (102, 138, 74)]:
        body += arc(772, 512, r, 90, 180, "#ffffff", width, 0.09)
        body += arc(772, 512, r, 90, sweep, "url(#g)", width)
    return tile(grad("g", PURPLE, PINK, 440, 840, 840, 180), body)


def letter():
    """An E made of an edge and three level meters."""
    body = '<rect x="264" y="264" width="104" height="496" rx="52" fill="url(#v)"/>'
    for y, length in [(264, 396), (460, 270), (656, 342)]:
        body += f'<rect x="420" y="{y}" width="396" height="104" rx="52" fill="#ffffff" fill-opacity="0.08"/>'
        body += f'<rect x="420" y="{y}" width="{length}" height="104" rx="52" fill="url(#g)"/>'
    defs = grad("g", PURPLE, PINK, 420, 0, 816, 0) + grad("v", "#c4a1ff", PURPLE, 0, 264, 0, 760)
    return tile(defs, body)


def screen():
    """A screen with the strip on its edge: says what the app is."""
    body = '<rect x="212" y="276" width="600" height="472" rx="56" fill="#000000" fill-opacity="0.45" stroke="#ffffff" stroke-opacity="0.22" stroke-width="12"/>'
    body += '<rect x="634" y="306" width="148" height="412" rx="34" fill="url(#g)"/>'
    for y, sweep in [(384, 200), (512, 130), (640, 240)]:
        body += arc(708, y, 40, 135, 270, "#ffffff", 20, 0.3)
        body += arc(708, y, 40, 135, sweep, "#ffffff", 20)
    for y, length in [(380, 270), (470, 190), (560, 230)]:
        body += f'<rect x="272" y="{y}" width="{length}" height="30" rx="15" fill="#ffffff" fill-opacity="0.14"/>'
    return tile(grad("g", PURPLE, PINK, 0, 306, 0, 718), body)


def neon():
    """Cyberpunk flavour: a cut-corner tile, cyan and pink, one pulse line."""
    cut = "M 236 176 H 700 L 848 324 V 848 H 324 L 176 700 V 236 Z"
    body = f'<path d="{cut}" fill="none" stroke="#fcee0a" stroke-width="16" stroke-opacity="0.95"/>'
    pulse = "M 250 540 H 372 L 432 372 L 530 676 L 604 468 L 648 540 H 774"
    for width, opacity in [(96, 0.14), (50, 1.0)]:
        body += (f'<path d="{pulse}" fill="none" stroke="url(#g)" stroke-width="{width}" '
                 f'stroke-opacity="{opacity}" stroke-linecap="round" stroke-linejoin="round"/>')
    return tile(grad("g", CYAN, PINK, 250, 0, 774, 0), body, "#15151f", "#05050a")


# Blends of 1 and 2: the gauge's dial with the docked edge.
EDGE = '<rect x="772" y="100" width="152" height="824" fill="url(#v)"/>'


def blend_defs():
    return grad("g", PURPLE, PINK, 260, 760, 760, 260) + grad("v", PINK, PURPLE, 0, 100, 0, 924)


def dial(cx, cy, r, width, start, track, sweep, dot=True):
    """The gauge: a faint track, a soft glow, the reading and its tip."""
    body = arc(cx, cy, r, start, track, "#ffffff", width, 0.09)
    body += arc(cx, cy, r, start, sweep, "url(#g)", width + 40, 0.18)
    body += arc(cx, cy, r, start, sweep, "url(#g)", width)
    if dot:
        x, y = point(cx, cy, r, start + sweep)
        body += f'<circle cx="{x:.1f}" cy="{y:.1f}" r="{width * 0.28:.0f}" fill="#ffffff"/>'
    return body


def emerging():
    return tile(blend_defs(), dial(660, 512, 306, 112, 70, 220, 168) + EDGE)


def rings():
    body = dial(690, 512, 320, 88, 75, 210, 162) + dial(690, 512, 170, 88, 75, 210, 108, False)
    return tile(blend_defs(), body + EDGE)


def beside():
    return tile(blend_defs(), dial(446, 530, 226, 96, 135, 270, 198) + EDGE)


def needle():
    """Half a dial on the edge, with a needle so it cannot be read as a letter."""
    body = dial(772, 512, 314, 116, 90, 180, 130, False) + EDGE
    x, y = point(772, 512, 206, 220)
    body += (f'<path d="M 772 512 L {x:.1f} {y:.1f}" stroke="#ffffff" stroke-width="40" '
             'stroke-linecap="round"/>')
    body += '<circle cx="772" cy="512" r="66" fill="#ffffff"/>'
    return tile(blend_defs(), body)


for name, make in [("1-gauge", gauge), ("2-docked", docked), ("3-letter", letter),
                   ("4-screen", screen), ("5-pulse", neon), ("6a-emerging", emerging),
                   ("6b-rings", rings), ("6c-beside", beside), ("6d-needle", needle)]:
    open(f"{name}.svg", "w").write(make())
    print(name)
