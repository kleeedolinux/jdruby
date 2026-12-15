// Builds brand/og-image.svg (and site/src/assets/og-image.svg): the night sky,
// the faceted moon, the headline. All type is converted to outlines with
// opentype.js, so rendering needs no fonts. Run from site/:
//   npm install --no-save opentype.js && node ../brand/tools/build-og.mjs
import { readFileSync, writeFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { createRequire } from 'node:module';

const brand = join(dirname(fileURLToPath(import.meta.url)), '..');
const site = join(brand, '..', 'site');
const require = createRequire(join(site, 'package.json'));
const opentype = require('opentype.js');
const { facetMoon, starField, sparkle } = await import(pathToFileURL(join(site, 'src/lib/moon.mjs')).href);
const logo = JSON.parse(readFileSync(join(site, 'src/data/logo.json'), 'utf8'));

const load = (f) => {
  const b = readFileSync(join(site, 'node_modules/@fontsource/instrument-serif/files', f));
  return opentype.parse(b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength));
};
const roman = load('instrument-serif-latin-400-normal.woff');
const italic = load('instrument-serif-latin-400-italic.woff');
const text = (font, s, x, y, size) => {
  const p = font.getPath(s, x, y, size, { kerning: true });
  return { d: p.toPathData(1), w: font.getAdvanceWidth(s, size, { kerning: true }) };
};

const W = 1200;
const H = 630;
const stars = starField(120, W, H, 77)
  .map((s) => `<circle cx="${s.x}" cy="${s.y}" r="${s.r}" fill="#EFEAF9" opacity="${s.o}"/>`)
  .join('');

// Moon: same geometry and colour ramp as src/components/Moon.astro.
const m = facetMoon({ R: 100, steps: 11, seed: 7, shift: 0.44, inner: 0.88, angle: -38 });
const stops = [
  [0, [36, 30, 82]],
  [0.35, [92, 76, 196]],
  [0.62, [180, 166, 255]],
  [0.82, [230, 222, 255]],
  [1, [255, 214, 150]],
];
const mix = (t) => {
  for (let i = 1; i < stops.length; i++) {
    const [t1, c1] = stops[i];
    const [t0, c0] = stops[i - 1];
    if (t <= t1) {
      const k = (t - t0) / (t1 - t0);
      return `rgb(${c0.map((c, j) => Math.round(c + (c1[j] - c) * k)).join(',')})`;
    }
  }
  return 'rgb(255,214,150)';
};
const moon =
  `<g transform="translate(1060 290) scale(1.9)">` +
  `<circle r="100" fill="#0E0C26" fill-opacity=".6" stroke="#CFC6FF" stroke-opacity=".28" stroke-width=".5"/>` +
  `<circle r="116" fill="none" stroke="#CFC6FF" stroke-opacity=".28" stroke-width=".5"/>` +
  m.facets.map((f) => `<path d="${f.d}" fill="${mix(Math.pow(f.tone, 1.5))}" stroke="#0E0C26" stroke-opacity=".55" stroke-width=".45" stroke-linejoin="round"/>`).join('') +
  `<path d="${m.outline}" fill="none" stroke="#FFD696" stroke-opacity=".7" stroke-width=".6"/></g>`;

const size = 124;
const l1 = text(roman, 'Dream in Ruby.', 72, 370, size);
const run = text(roman, 'Run ', 72, 500, size);
const nat = text(italic, 'native.', 72 + run.w, 500, size);
const url = text(italic, 'jdruby-lang.org', 72, 575, 30);
const g = logo.MARK;
const mark =
  `<g transform="translate(72 64) scale(0.75)"><path fill="#EFEAF9" d="${g.silhouette}"/><path fill="#CFC6FF" d="${g.facetsMid}"/>` +
  `<path fill="#B4A6FF" d="${g.facetsLit}"/><path fill="#FFC670" d="${g.star}"/>` +
  `<path fill="#EFEAF9" transform="translate(${logo.horizontal.wordX} ${logo.horizontal.baseline})" d="${logo.horizontal.d}"/></g>`;

const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${W} ${H}" width="${W}" height="${H}" role="img" aria-labelledby="og-t">
<title id="og-t">JDRuby: Dream in Ruby. Run native.</title>
<defs>
<linearGradient id="sky" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#0E0C26"/><stop offset=".7" stop-color="#1B1647"/><stop offset="1" stop-color="#3E2A63"/></linearGradient>
<radialGradient id="glow" cx=".78" cy=".45" r=".5"><stop offset="0" stop-color="#7A6BEA" stop-opacity=".32"/><stop offset="1" stop-color="#7A6BEA" stop-opacity="0"/></radialGradient>
</defs>
<rect width="${W}" height="${H}" fill="url(#sky)"/><rect width="${W}" height="${H}" fill="url(#glow)"/>
${stars}
<path fill="#FFC670" d="${sparkle(640, 120, 7)}${sparkle(1130, 560, 5)}"/>
${moon}
${mark}
<path fill="#EFEAF9" d="${l1.d}${run.d}"/>
<path fill="#FFC670" d="${nat.d}"/>
<path fill="#B7AFD8" d="${url.d}"/>
</svg>
`;
writeFileSync(join(brand, 'og-image.svg'), svg);
writeFileSync(join(site, 'src/assets/og-image.svg'), svg);
console.log('og-image.svg', svg.length, 'bytes');
