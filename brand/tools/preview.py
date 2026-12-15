"""Rough PNG previews of the brand SVGs (needs Pillow).

Usage: python brand/tools/preview.py
Writes brand/preview/*.png. This is a checking aid, not an export tool: it only
understands the SVG subset the logo files use (absolute M L H V A Z path
commands, rect, translate/scale groups, flat fills and round strokes) and it
skips gradients and <text>. Use a real renderer for production PNGs.
"""
import glob
import math
import os
import re
import xml.etree.ElementTree as ET

from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
BRAND = os.path.dirname(HERE)
OUT = os.path.join(BRAND, "preview")
NS = "{http://www.w3.org/2000/svg}"
SS = 4  # supersampling


def arc_points(x1, y1, rx, ry, large, sweep, x2, y2, steps=48):
    """SVG endpoint arc (no x-axis rotation) flattened to points."""
    dx, dy = (x1 - x2) / 2, (y1 - y2) / 2
    lam = (dx * dx) / (rx * rx) + (dy * dy) / (ry * ry)
    if lam > 1:
        rx, ry = rx * math.sqrt(lam), ry * math.sqrt(lam)
    num = rx * rx * ry * ry - rx * rx * dy * dy - ry * ry * dx * dx
    den = rx * rx * dy * dy + ry * ry * dx * dx
    coef = math.sqrt(max(0.0, num / den)) * (-1 if large == sweep else 1)
    cxp, cyp = coef * rx * dy / ry, -coef * ry * dx / rx
    cx, cy = cxp + (x1 + x2) / 2, cyp + (y1 + y2) / 2
    a1 = math.atan2((dy - cyp) / ry, (dx - cxp) / rx)
    a2 = math.atan2((-dy - cyp) / ry, (-dx - cxp) / rx)
    da = a2 - a1
    if sweep and da < 0:
        da += 2 * math.pi
    if not sweep and da > 0:
        da -= 2 * math.pi
    return [(cx + rx * math.cos(a1 + da * i / steps), cy + ry * math.sin(a1 + da * i / steps))
            for i in range(1, steps + 1)]


def subpaths(d):
    toks = re.findall(r"[MLHVAZ]|-?\d*\.?\d+", d)
    out, cur, i, x, y, closed = [], [], 0, 0.0, 0.0, False
    while i < len(toks):
        c = toks[i]
        i += 1
        if c == "M":
            if cur:
                out.append((cur, closed))
            x, y = float(toks[i]), float(toks[i + 1])
            i += 2
            cur, closed = [(x, y)], False
        elif c == "L":
            x, y = float(toks[i]), float(toks[i + 1])
            i += 2
            cur.append((x, y))
        elif c == "H":
            x = float(toks[i])
            i += 1
            cur.append((x, y))
        elif c == "V":
            y = float(toks[i])
            i += 1
            cur.append((x, y))
        elif c == "A":
            rx, ry, _rot, large, sweep, x2, y2 = (float(t) for t in toks[i:i + 7])
            i += 7
            cur.extend(arc_points(x, y, rx, ry, int(large), int(sweep), x2, y2))
            x, y = x2, y2
        elif c == "Z":
            closed = True
            x, y = cur[0]
    if cur:
        out.append((cur, closed))
    return out


def parse_transform(t):
    tx = ty = 0.0
    s = 1.0
    for name, args in re.findall(r"(translate|scale)\(([^)]*)\)", t or ""):
        v = [float(a) for a in re.split(r"[ ,]+", args.strip())]
        if name == "translate":
            tx, ty = tx + s * v[0], ty + s * (v[1] if len(v) > 1 else 0)
        else:
            s *= v[0]
    return tx, ty, s


def colour(c):
    if not c or c == "none" or c.startswith("url("):
        return None
    return c


def draw(node, d, k, state):
    tx, ty, s, style = state
    ntx, nty, ns = parse_transform(node.get("transform"))
    tx, ty, s = tx + s * ntx, ty + s * nty, s * ns
    style = dict(style)
    for key in ("fill", "stroke", "stroke-width"):
        if node.get(key) is not None:
            style[key] = node.get(key)
    tag = node.tag.replace(NS, "")

    def pt(p):
        return ((tx + s * p[0]) * k, (ty + s * p[1]) * k)

    if tag == "rect":
        fill = colour(style.get("fill", "#000"))
        if fill:
            x, y = float(node.get("x", 0)), float(node.get("y", 0))
            w, h = float(node.get("width")), float(node.get("height"))
            r = float(node.get("rx", 0)) * s * k
            d.rounded_rectangle([pt((x, y)), pt((x + w, y + h))], radius=r, fill=fill)
    elif tag == "path":
        fill = colour(style.get("fill", "#000"))
        stroke = colour(style.get("stroke"))
        width = float(style.get("stroke-width", 1)) * s * k
        for pts, closed in subpaths(node.get("d")):
            pp = [pt(p) for p in pts]
            if fill and len(pp) > 2:
                d.polygon(pp, fill=fill)
            if stroke:
                line = pp + [pp[0]] if closed else pp
                d.line(line, fill=stroke, width=round(width), joint="curve")
                r = width / 2
                for (px, py) in line:
                    d.ellipse([px - r, py - r, px + r, py + r], fill=stroke)
    for child in node:
        draw(child, d, k, (tx, ty, s, style))


def render(path, px_width, bg):
    root = ET.parse(path).getroot()
    _, _, vw, vh = (float(v) for v in root.get("viewBox").split())
    k = px_width / vw * SS
    img = Image.new("RGB", (round(vw * k), round(vh * k)), bg)
    draw(root, ImageDraw.Draw(img), k, (0.0, 0.0, 1.0, {}))
    return img.resize((px_width, round(vh * px_width / vw)), Image.LANCZOS)


def main():
    os.makedirs(OUT, exist_ok=True)
    files = sorted(glob.glob(os.path.join(BRAND, "logo", "*.svg"))) + [os.path.join(BRAND, "og-image.svg")]
    for f in files:
        name = os.path.splitext(os.path.basename(f))[0]
        dark = "on-dark" in name or "mono-light" in name or name == "og-image"
        bg = "#0D0B23" if dark else "#FBFAFE"
        widths = [600] if name == "og-image" else [16, 32, 64, 256] if "mark" in name or name == "favicon" else [140, 480]
        for w in widths:
            render(f, w, bg).save(os.path.join(OUT, f"{name}-{w}.png"))
    # contact sheet
    sheet = Image.new("RGB", (1040, 900), "#FBFAFE")
    dr = ImageDraw.Draw(sheet)
    dr.rectangle([520, 0, 1040, 900], fill="#0D0B23")
    L = os.path.join(BRAND, "logo")
    for col, (suffix, bg) in enumerate((("", "#FBFAFE"), ("-on-dark", "#0D0B23"))):
        x0 = col * 520 + 20
        sheet.paste(render(os.path.join(L, f"jdruby-logo-horizontal{suffix}.svg"), 480, bg), (x0, 20))
        sheet.paste(render(os.path.join(L, f"jdruby-logo-stacked{suffix}.svg"), 300, bg), (x0, 170))
        sheet.paste(render(os.path.join(L, f"jdruby-mark{suffix}.svg"), 160, bg), (x0 + 320, 190))
        mono = "-mono-dark" if col == 0 else "-mono-light"
        sheet.paste(render(os.path.join(L, f"jdruby-logo-horizontal{mono}.svg"), 300, bg), (x0, 420))
        sheet.paste(render(os.path.join(L, f"jdruby-mark{mono}.svg"), 80, bg), (x0 + 340, 420))
        x = x0
        for w in (64, 32, 16):
            sheet.paste(render(os.path.join(L, f"jdruby-mark{suffix}.svg"), w, bg), (x, 540))
            sheet.paste(render(os.path.join(L, "favicon.svg"), w, bg), (x, 620))
            x += w + 20
        sheet.paste(render(os.path.join(L, f"jdruby-logo-horizontal{suffix}.svg"), 96, bg), (x0, 710))
        # 16 px mark enlarged 8x with nearest-neighbour, to judge the small size
        sheet.paste(render(os.path.join(L, f"jdruby-mark{suffix}.svg"), 16, bg).resize((128, 128), Image.NEAREST), (x0 + 200, 560))
        sheet.paste(render(os.path.join(L, "favicon.svg"), 16, bg).resize((128, 128), Image.NEAREST), (x0 + 350, 560))
    sheet.save(os.path.join(OUT, "contact-sheet.png"))
    print("wrote", len(os.listdir(OUT)), "files to", OUT)


if __name__ == "__main__":
    main()
