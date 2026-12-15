// Generates brand/tokens.json from site/src/styles/tokens.css and copies the
// CSS and JSON into brand/ and site/public/brand/. Run: node brand/tools/tokens-json.mjs
import { readFileSync, writeFileSync, copyFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const brand = join(dirname(fileURLToPath(import.meta.url)), '..');
const site = join(brand, '..', 'site');
const css = readFileSync(join(site, 'src/styles/tokens.css'), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');

const block = (selectorRe) => {
  const m = css.match(selectorRe);
  if (!m) throw new Error(`block not found: ${selectorRe}`);
  const out = {};
  for (const [, k, v] of m[1].matchAll(/--jd-([\w-]+):\s*([^;]+);/g)) out[k] = v.trim();
  return out;
};
const root = block(/^:root\s*\{([\s\S]*?)\n\}/m);
const light = block(/:root,\s*\[data-theme="light"\]\s*\{([\s\S]*?)\n\}/);
const dark = block(/\n\[data-theme="dark"\]\s*\{([\s\S]*?)\n\}/);
const pick = (o, re) => Object.fromEntries(Object.entries(o).filter(([k]) => re.test(k)));

const json = {
  meta: {
    name: 'JDRuby design tokens',
    direction: 'First Light, editorial edition (v2)',
    note: 'Generated from site/src/styles/tokens.css by brand/tools/tokens-json.mjs. Do not edit by hand.',
  },
  palette: pick(root, /^(indigo|amber|rose|night|dusk|ink|mist|haze|vellum|white)/),
  typography: pick(root, /^(font|text|leading|weight|tracking|measure)/),
  space: pick(root, /^(space|gutter|col-gap|max)/),
  radius: pick(root, /^radius/),
  motion: pick(root, /^(duration|ease)/),
  decorative: pick(root, /^(sky|horizon)/),
  themes: { light, dark },
};
writeFileSync(join(brand, 'tokens.json'), JSON.stringify(json, null, 2) + '\n');
copyFileSync(join(site, 'src/styles/tokens.css'), join(brand, 'tokens.css'));
copyFileSync(join(brand, 'tokens.json'), join(site, 'public/brand/tokens.json'));
copyFileSync(join(brand, 'tokens.css'), join(site, 'public/brand/tokens.css'));
console.log('tokens.json:', Object.keys(json.palette).length, 'palette colours');
