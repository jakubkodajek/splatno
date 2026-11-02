// Checks WCAG 2.2 contrast of the design tokens in src/styles/tokens.css.
// Text pairs need 4.5:1 (success criterion 1.4.3); borders and other
// non-text indicators need 3:1 (1.4.11). https://www.w3.org/TR/WCAG22/
//
// Run: npm run check:contrast

import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../src/styles/tokens.css", import.meta.url), "utf8");
const block = css.match(/:root\[data-theme="light"\]\s*\{([^}]*)\}/);
if (!block) throw new Error("light theme block not found in tokens.css");

const tokens = Object.fromEntries(
  [...block[1].matchAll(/--([\w-]+):\s*(#[0-9a-fA-F]{6})/g)].map((m) => [m[1], m[2]]),
);

const TEXT = 4.5;
const NON_TEXT = 3;
const pairs = [
  ["text", "bg", TEXT],
  ["text", "surface", TEXT],
  ["text-muted", "bg", TEXT],
  ["text-muted", "surface", TEXT],
  ["accent", "bg", TEXT],
  ["accent", "surface", TEXT],
  ["accent-text", "accent", TEXT],
  ["positive", "surface", TEXT],
  ["positive", "bg", TEXT],
  ["negative", "surface", TEXT],
  ["negative", "bg", TEXT],
  ["warning", "surface", TEXT],
  ["warning", "bg", TEXT],
  ["accent", "surface", NON_TEXT],
];

function luminance(hex) {
  const channels = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
  const [r, g, b] = channels.map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function ratio(a, b) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

let failed = false;
for (const [fg, bg, min] of pairs) {
  if (!tokens[fg] || !tokens[bg]) {
    console.error(`missing token --${fg} or --${bg}`);
    failed = true;
    continue;
  }
  const r = ratio(tokens[fg], tokens[bg]);
  const ok = r >= min;
  failed ||= !ok;
  console.log(`${ok ? "ok  " : "FAIL"} ${fg} on ${bg}: ${r.toFixed(2)}:1 (needs ${min}:1)`);
}
process.exit(failed ? 1 : 0);
