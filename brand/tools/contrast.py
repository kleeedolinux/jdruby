"""WCAG 2.x contrast check for the JDRuby palette.

Usage: python brand/tools/contrast.py
Prints the contrast ratio of every text/background pair recommended in BRAND.md
and exits with status 1 if a pair is below its required level.
"""
import sys


def lum(hex_colour):
    h = hex_colour.lstrip("#")
    chans = [int(h[i:i + 2], 16) / 255 for i in (0, 2, 4)]
    lin = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in chans]
    return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]


def ratio(a, b):
    la, lb = lum(a), lum(b)
    hi, lo = max(la, lb), min(la, lb)
    return (hi + 0.05) / (lo + 0.05)


# (label, foreground, background, minimum ratio)
PAIRS = [
    # ---- v2 "dream editorial" ----
    # light theme: Vellum page, Vellum Surface, Vellum Shade (tied/slower rows, inline code)
    ("L text / vellum", "#17142F", "#F6F1E7", 4.5),
    ("L text / surface", "#17142F", "#FBF8F2", 4.5),
    ("L text / vellum shade", "#17142F", "#ECE4D4", 4.5),
    ("L muted / vellum", "#57506A", "#F6F1E7", 4.5),
    ("L muted / vellum shade", "#57506A", "#ECE4D4", 4.5),
    ("L link / vellum", "#4B3CC9", "#F6F1E7", 4.5),
    ("L link-hover / vellum", "#2A1F86", "#F6F1E7", 4.5),
    ("L accent-text / vellum", "#8A5200", "#F6F1E7", 4.5),
    ("L accent-text / vellum shade", "#8A5200", "#ECE4D4", 4.5),
    ("L win / vellum", "#2A1F86", "#F6F1E7", 4.5),
    ("L lose / vellum", "#9A3B2A", "#F6F1E7", 4.5),
    ("L lose / vellum shade", "#9A3B2A", "#ECE4D4", 4.5),
    ("L success / vellum", "#1D6B47", "#F6F1E7", 4.5),
    ("L ink / amber button", "#17142F", "#FFB547", 4.5),
    ("L ink / amber button hover", "#17142F", "#FFC670", 4.5),
    ("L rule / vellum (UI 3:1)", "#57506A", "#F6F1E7", 3.0),
    ("L docs orange / orange-low", "#8A5200", "#F6E6C8", 4.5),
    ("L docs red / red-low", "#9A3B2A", "#F6E0D8", 4.5),
    ("L docs green / green-low", "#1D6B47", "#E1EFE3", 4.5),
    ("L docs blue / blue-low", "#1F5FBF", "#E3E9F4", 4.5),
    ("L docs body / vellum", "#2F2A5C", "#F6F1E7", 4.5),
    # dark theme: Night, the sky gradient stops, Code Night, Twilight
    ("D text / night", "#EFEAF9", "#0E0C26", 4.5),
    ("D text / hero bottom", "#EFEAF9", "#131036", 4.5),
    ("D text / sky 55%", "#EFEAF9", "#1B1647", 4.5),
    ("D text / sky bottom (dusk violet)", "#EFEAF9", "#3E2A63", 4.5),
    ("D text / twilight", "#EFEAF9", "#241E52", 4.5),
    ("D muted / night", "#B7AFD8", "#0E0C26", 4.5),
    ("D muted / hero bottom", "#B7AFD8", "#131036", 4.5),
    ("D muted / sky bottom", "#B7AFD8", "#3E2A63", 4.5),
    ("D muted / twilight", "#B7AFD8", "#241E52", 4.5),
    ("D accent / night", "#FFC670", "#0E0C26", 4.5),
    ("D accent / sky bottom", "#FFC670", "#3E2A63", 4.5),
    ("D accent / twilight", "#FFC670", "#241E52", 4.5),
    ("D link / night", "#CFC6FF", "#0E0C26", 4.5),
    ("D link / sky bottom", "#CFC6FF", "#3E2A63", 4.5),
    ("D lose / night", "#F2A28A", "#0E0C26", 4.5),
    ("D lose / twilight", "#F2A28A", "#241E52", 4.5),
    ("D lose / sky bottom", "#F2A28A", "#3E2A63", 4.5),
    ("D night / amber button", "#17142F", "#FFC670", 4.5),
    ("D docs body / night", "#DCD6EF", "#0E0C26", 4.5),
    ("D docs orange / orange-low", "#FFC670", "#3A2A0C", 4.5),
    ("D docs red / red-low", "#F2A28A", "#3D1420", 4.5),
    ("D border-strong / night (UI 3:1)", "#6E68A0", "#0E0C26", 3.0),
    # the dawn band: text sits on the upper two thirds of its gradient
    ("Dawn text / 0%", "#EFEAF9", "#3E2A63", 4.5),
    ("Dawn text / 45%", "#EFEAF9", "#4A2F68", 4.5),
    ("Dawn text / 72%", "#EFEAF9", "#6A3B6C", 4.5),
    ("Dawn ink / amber button", "#17142F", "#FFC670", 4.5),
    # code on vellum surface
    ("CL text", "#17142F", "#FBF8F2", 4.5),
    ("CL comment", "#625B73", "#FBF8F2", 4.5),
    ("CL keyword", "#4B3CC9", "#FBF8F2", 4.5),
    ("CL string", "#0B6B67", "#FBF8F2", 4.5),
    ("CL number", "#8A5200", "#FBF8F2", 4.5),
    ("CL constant", "#8A2A9E", "#FBF8F2", 4.5),
    ("CL symbol", "#1F5FBF", "#FBF8F2", 4.5),
    ("CL method", "#2F2A5C", "#FBF8F2", 4.5),
    ("CL variable", "#9A3B2A", "#FBF8F2", 4.5),
    # code on Code Night
    ("CD text", "#E9E6F8", "#131030", 4.5),
    ("CD comment", "#9A94BE", "#131030", 4.5),
    ("CD docs comment", "#8F8AB3", "#131030", 4.5),
    ("CD keyword", "#B4A6FF", "#131030", 4.5),
    ("CD string", "#5EDDD0", "#131030", 4.5),
    ("CD number", "#FFC670", "#131030", 4.5),
    ("CD constant", "#E79CF5", "#131030", 4.5),
    ("CD symbol", "#8CB8FF", "#131030", 4.5),
    ("CD method", "#D9D3FF", "#131030", 4.5),
    ("CD variable", "#FF9DAB", "#131030", 4.5),
    # the mark (graphics, 3:1)
    ("Mark deep indigo / vellum", "#2A1F86", "#F6F1E7", 3.0),
    ("Mark dusk indigo / vellum", "#4B3CC9", "#F6F1E7", 3.0),
    ("Mark mist / night", "#EFEAF9", "#0E0C26", 3.0),
    ("Mark star amber / night", "#FFC670", "#0E0C26", 3.0),
    ("Mark lilac / night", "#B4A6FF", "#0E0C26", 3.0),
    ("Mark star amber / vellum", "#C77400", "#F6F1E7", 3.0),
    # informational: the lightest facet on vellum is decorative, inside the ink silhouette
    ("Mark lit facet / vellum (decorative, no target)", "#8E7EF5", "#F6F1E7", 1.0),
]

failed = 0
for label, fg, bg, need in PAIRS:
    r = ratio(fg, bg)
    ok = r >= need
    failed += 0 if ok else 1
    print(f"{'ok  ' if ok else 'FAIL'} {r:5.2f}:1 (need {need})  {fg} on {bg}  {label}")
print(f"{len(PAIRS)} pairs, {failed} below target")
sys.exit(1 if failed else 0)
