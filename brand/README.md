# JDRuby brand kit

Everything needed to build the JDRuby site and materials. Direction: **First Light** (night indigo, crystalline lilac, one amber edge of dawn).

## Files

| Path | What it is |
|------|------------|
| `BRAND.md` | The brand guide: positioning, taglines, story placeholder, voice, messaging pillars, naming, words to avoid, honest-claims rules, palette with contrast ratios, typography, logo rules, code style |
| `copy.md` | Ready-to-paste website copy in English and pt-BR |
| `tokens.css` | CSS custom properties (`--jd-*`): colours, type, spacing, radii, shadows, light/dark themes, and the `.jd-code` Ruby sample style |
| `tokens.json` | The same values for tooling |
| `og-image.svg` | 1200 × 630 social card master |
| `logo/jdruby-mark*.svg` | The Dream J mark: colour, `-on-dark`, `-mono-dark`, `-mono-light` |
| `logo/jdruby-logo-horizontal*.svg` | Mark + wordmark side by side, same four variants |
| `logo/jdruby-logo-stacked*.svg` | Mark above wordmark, same four variants |
| `logo/favicon.svg` | Mark on a rounded Night tile |
| `tools/build-logo.mjs` | Builds every logo SVG and `logo/geometry.json` from one geometry; the wordmark is outlined from Instrument Serif (run from `site/` after `npm install --no-save opentype.js`) |
| `tools/build-og.mjs` | Builds `og-image.svg` with outlined type |
| `tools/tokens-json.mjs` | Copies `site/src/styles/tokens.css` here and generates `tokens.json` |
| `tools/contrast.py` | Recomputes every WCAG contrast ratio quoted in `BRAND.md`; exits 1 if a pair is below target |
| `tools/preview.py` | Draws rough PNG previews of the SVGs into `preview/` (needs Pillow) |
| `preview/` | Generated previews; `contact-sheet.png` shows all variants and the 16 px size. Safe to delete and regenerate |

## How to use

**Site CSS.** Load `tokens.css` first and use only `--jd-*` variables in components:

```css
body { background: var(--jd-bg); color: var(--jd-text); font-family: var(--jd-font-text); }
h1, h2, h3 { font-family: var(--jd-font-display); letter-spacing: var(--jd-tracking-display); }
a { color: var(--jd-link); }
.button { background: var(--jd-primary); color: var(--jd-text-on-primary); border-radius: var(--jd-radius-md); }
```

**Themes.** Light is the default; dark follows the operating system. A theme switch sets `data-theme="light"` or `data-theme="dark"` on `<html>` and that wins over the system setting. Remove the attribute to return to "system".

**Fonts.** Instrument Serif (400, 400 italic), Instrument Sans (variable) and JetBrains Mono (400), all SIL Open Font License. Self-host the WOFF2 files (for example from the Fontsource packages) with `font-display: swap`. `tokens.css` only names the families; it does not load them.

**Logo.** Header: `logo/jdruby-logo-horizontal.svg` on light, `-on-dark` on dark. One way to switch:

```html
<picture>
  <source srcset="/brand/logo/jdruby-logo-horizontal-on-dark.svg" media="(prefers-color-scheme: dark)">
  <img src="/brand/logo/jdruby-logo-horizontal.svg" alt="JDRuby" width="150" height="40">
</picture>
```

If the site has a manual theme switch, inline both SVGs and show one by `[data-theme]` instead. Clear space, minimum sizes and the "do not" list are in `BRAND.md` section 9.5.

**Favicon.** `<link rel="icon" href="/favicon.svg" type="image/svg+xml">`. Export 32 px and 180 px PNGs from the same file for older browsers and the Apple touch icon.

**Social card.** Export `og-image.svg` to a 1200 × 630 PNG with the brand fonts installed and reference the PNG in `og:image`. Social networks do not accept SVG.

**Code samples.** Wrap highlighted Ruby in `<pre class="jd-code">`. Map the highlighter's token classes to `comment`, `keyword`, `string`, `number`, `constant`, `symbol`, `function`/`method`, `variable`. For a dark sample on a light page add `data-theme="dark"` to the `<pre>`.

**Copy.** Take text from `copy.md` as it is. Before changing a number, read the honest-claims rules in `BRAND.md` section 8.

## Checks

```
python brand/tools/contrast.py    # all text/background pairs, WCAG AA
python brand/tools/preview.py     # PNG previews in brand/preview/
```

## Open decisions for the lead

- The tagline (recommended: "Dream in Ruby. Run native." / "Sonhe em Ruby. Rode nativo.").
- The "Julia's Dream" story in `BRAND.md` section 3 is a placeholder.
- The licence under which the logo files are published.
