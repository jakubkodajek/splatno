// Checks WCAG 2.2 contrast of the design tokens in src/styles/tokens.css.
// Text pairs need 4.5:1 (success criterion 1.4.3); borders and other
// non-text indicators need 3:1 (1.4.11). https://www.w3.org/TR/WCAG22/
//
// Run: npm run check:contrast

import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../src/styles/tokens.css", import.meta.url), "utf8");

function tokensOf(selector) {
  const escaped = selector.replace(/[[\]()":]/g, "\\$&");
  const block = css.match(new RegExp(`${escaped}\\s*\\{([^}]*)\\}`));
  if (!block) throw new Error(`${selector} block not found in tokens.css`);
  return Object.fromEntries(
    [...block[1].matchAll(/--([\w-]+):\s*(#[0-9a-fA-F]{6})/g)].map((m) => [m[1], m[2]]),
  );
}

const themes = {
  light: tokensOf(':root[data-theme="light"]'),
  dark: tokensOf(':root[data-theme="dark"]'),
};
// The dark values appear twice (system preference and explicit choice).
const systemDark = tokensOf(':root:not([data-theme="light"])');

const TEXT = 4.5;
const NON_TEXT = 3;
const pairs = [
  ["text", "bg", TEXT],
  ["text", "surface", TEXT],
  ["text", "sidebar", TEXT],
  ["text", "surface-subtle", TEXT],
  ["text", "surface-hover", TEXT],
  ["text-muted", "bg", TEXT],
  ["text-muted", "surface", TEXT],
  ["text-muted", "sidebar", TEXT],
  ["text-muted", "surface-subtle", TEXT],
  ["accent", "bg", TEXT],
  ["accent", "surface", TEXT],
  ["accent", "surface-subtle", TEXT],
  ["accent", "accent-subtle", TEXT],
  ["accent-text", "accent", TEXT],
  ["accent-text", "accent-hover", TEXT],
  ["positive", "surface", TEXT],
  ["positive", "bg", TEXT],
  ["positive", "positive-subtle", TEXT],
  ["negative", "surface", TEXT],
  ["negative", "negative-subtle", TEXT],
  ["negative", "bg", TEXT],
  ["warning", "surface", TEXT],
  ["warning", "warning-subtle", TEXT],
  ["warning", "bg", TEXT],
  // Hlídač: highlighted deadline rows and the estimate cards.
  ["text", "warning-subtle", TEXT],
  ["text-muted", "warning-subtle", TEXT],
  ["positive", "surface-subtle", TEXT],
  ["negative", "surface-subtle", TEXT],
  ["warning", "surface-subtle", TEXT],
  ["border-strong", "surface", NON_TEXT],
  ["accent", "surface", NON_TEXT],
  // Tag chips: name and icon on the chip fill, and the colour swatch
  // (a non-text indicator) on the card behind it.
  ...["gray", "red", "orange", "amber", "green", "teal", "blue", "violet", "pink"].flatMap((c) => [
    [`tag-${c}`, `tag-${c}-subtle`, TEXT],
    [`tag-${c}`, "surface", TEXT],
  ]),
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
for (const [name, tokens] of Object.entries(themes)) {
  for (const [fg, bg, min] of pairs) {
    if (!tokens[fg] || !tokens[bg]) {
      console.error(`${name}: missing token --${fg} or --${bg}`);
      failed = true;
      continue;
    }
    const r = ratio(tokens[fg], tokens[bg]);
    const ok = r >= min;
    failed ||= !ok;
    console.log(`${ok ? "ok  " : "FAIL"} ${name}: ${fg} on ${bg}: ${r.toFixed(2)}:1 (needs ${min}:1)`);
  }
}
if (JSON.stringify(systemDark) !== JSON.stringify(themes.dark)) {
  console.error("FAIL the two dark blocks in tokens.css differ");
  failed = true;
}
process.exit(failed ? 1 : 0);
