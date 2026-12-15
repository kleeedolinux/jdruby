// Builds every logo SVG in brand/logo/ from one geometry, and the wordmark
// as outlined paths from Instrument Serif (SIL OFL), so the files need no font.
//
// Run from site/ (it resolves opentype.js and the font from site/node_modules):
//   npm install --no-save opentype.js
//   node ../brand/tools/build-logo.mjs
import { writeFileSync, readFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const here = dirname(fileURLToPath(import.meta.url));
const brand = join(here, '..');
const site = join(brand, '..', 'site');
const require = createRequire(join(site, 'package.json'));
const opentype = require('opentype.js');
const fontFile = join(site, 'node_modules/@fontsource/instrument-serif/files/instrument-serif-latin-400-normal.woff');
const buf = readFileSync(fontFile);
const font = opentype.parse(buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength));

// ---- The mark: "Dream J". A J whose hook is a faceted crescent, and the dream star. ----
export const MARK = {
  silhouette:
    'M34 5H46V40L43.5 49L37 56L28 59.5L18.5 57L10.5 50L5 40.5L13.5 45L20.5 49.5L27.5 50.5L32.5 46.5L34 40Z',
  // Facets that catch the light, alternating with the base ink.
  facetsMid: 'M34 40H46L43.5 49L32.5 46.5ZM27.5 50.5L37 56L28 59.5ZM13.5 45L18.5 57L10.5 50Z',
  facetsLit: 'M32.5 46.5L43.5 49L37 56ZM20.5 49.5L28 59.5L18.5 57Z',
  star: 'M16 8L18.2 15.8L26 18L18.2 20.2L16 28L13.8 20.2L6 18L13.8 15.8Z',
};

export const PALETTES = {
  'on-light': { ink: '#2A1F86', mid: '#4B3CC9', lit: '#8E7EF5', star: '#C77400', word: '#17142F' },
  'on-dark': { ink: '#EFEAF9', mid: '#CFC6FF', lit: '#B4A6FF', star: '#FFC670', word: '#EFEAF9' },
  'mono-dark': { ink: '#17142F', mid: '#17142F', lit: '#17142F', star: '#17142F', word: '#17142F' },
  'mono-light': { ink: '#FFFFFF', mid: '#FFFFFF', lit: '#FFFFFF', star: '#FFFFFF', word: '#FFFFFF' },
};

const markG = (p, tf = '') =>
  `<g${tf ? ` transform="${tf}"` : ''}>` +
  `<path fill="${p.ink}" d="${MARK.silhouette}"/>` +
  (p.mid !== p.ink ? `<path fill="${p.mid}" d="${MARK.facetsMid}"/><path fill="${p.lit}" d="${MARK.facetsLit}"/>` : '') +
  `<path fill="${p.star}" d="${MARK.star}"/></g>`;

// ---- Wordmark ----
function wordPath(size, tracking) {
  const glyphs = font.stringToGlyphs('JDRuby');
  let x = 0;
  const scale = size / font.unitsPerEm;
  const parts = [];
  glyphs.forEach((g, i) => {
    parts.push(g.getPath(x, 0, size).toPathData(2));
    x += g.advanceWidth * scale + tracking;
    if (i < glyphs.length - 1) x += font.getKerningValue(g, glyphs[i + 1]) * scale;
  });
  const bb = font.getPath('JDRuby', 0, 0, size).getBoundingBox();
  return { d: parts.join(''), width: x - tracking, bb };
}

const svg = (w, h, body, title = 'JDRuby') =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" role="img" aria-label="${title}"><title>${title}</title>${body}</svg>\n`;

// Horizontal: mark 64 high; wordmark cap height matches the J stem (5..59.5).
const capH = font.charToGlyph('D').getBoundingBox().y2 / font.unitsPerEm;
const hSize = 40 / capH;
const hw = wordPath(hSize, 0.6);
const H_W = Math.ceil(76 + hw.width + 2);
const sSize = 30 / capH;
const sw = wordPath(sSize, 0.4);
const S_W = Math.ceil(Math.max(64, sw.width) + 4);

const out = {};
for (const [name, p] of Object.entries(PALETTES)) {
  const sfx = name === 'on-light' ? '' : `-${name}`;
  out[`jdruby-mark${sfx}.svg`] = svg(64, 64, markG(p));
  out[`jdruby-logo-horizontal${sfx}.svg`] = svg(
    H_W,
    72,
    markG(p) + `<path fill="${p.word}" transform="translate(76 57)" d="${hw.d}"/>`,
  );
  out[`jdruby-logo-stacked${sfx}.svg`] = svg(
    S_W,
    112,
    markG(p, `translate(${(S_W - 64) / 2} 0)`) +
      `<path fill="${p.word}" transform="translate(${(S_W - sw.width) / 2} ${104})" d="${sw.d}"/>`,
  );
}
// Favicon: Night tile, the on-dark mark slightly simplified (no lit facets below 32 px is fine).
const fp = PALETTES['on-dark'];
out['favicon.svg'] = svg(
  64,
  64,
  `<rect width="64" height="64" rx="14" fill="#0E0C26"/>` + markG(fp, 'translate(5.5 3.5) scale(0.86)'),
);
for (const [f, s] of Object.entries(out)) writeFileSync(join(brand, 'logo', f), s);
const geo = JSON.stringify({ MARK, PALETTES, horizontal: { width: H_W, wordX: 76, baseline: 57, d: hw.d }, stacked: { width: S_W, d: sw.d, wordWidth: sw.width } }, null, 1);
writeFileSync(join(brand, 'logo', 'geometry.json'), geo);
writeFileSync(join(site, 'src', 'data', 'logo.json'), geo);
console.log(Object.keys(out).join('\n'), '\nhorizontal', H_W, 'stacked', S_W);
