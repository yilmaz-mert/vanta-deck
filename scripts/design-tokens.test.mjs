// The design system's short lists (docs/ARCHITECTURE.md §4): what is not on them is a decision, not a one-off.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";

const SRC = new URL("../src/", import.meta.url);
const files = readdirSync(SRC, { recursive: true })
  .map((path) => path.replaceAll("\\", "/"))
  .filter((path) => path.endsWith(".tsx"))
  .map((path) => ({ path, text: readFileSync(new URL(path, SRC), "utf8") }));

/** Every match of `pattern` whose first group is not in `allowed`, as `file:line value`. */
const strays = (pattern, allowed) =>
  files.flatMap(({ path, text }) =>
    [...text.matchAll(pattern)].filter((m) => !allowed.includes(m[1])).map((m) => `${path}:${text.slice(0, m.index).split("\n").length} ${m[0]}`),
  );

test("the pages are found", () => assert.ok(files.length > 50));

test("text has six sizes", () => {
  assert.deepEqual(strays(/\btext-\[([\d.]+(?:px|rem|em))\]/g, ["11px", "12px", "13px", "15px", "20px", "28px"]), []);
  // Tailwind's own names are a second scale beside it.
  assert.deepEqual(strays(/(?<![\w-])text-(xs|sm|base|lg|xl|[2-9]xl)(?![\w-])/g, []), []);
});

test("a corner outside the theme's scale is one of those worked out already", () => {
  const known = ["2px", "3px", "5px", "6px", "7px", "9px", "10px", "11px", "12px", "13px", "14px", "16px", "18px", "inherit"];
  assert.deepEqual(strays(/\brounded(?:-[a-z]{1,2})?-\[([^\]]+)\]/g, known), []);
});

test("a panel's title has an icon only where it tells two panels apart", () => {
  // Its own props only: an `icon` inside `aside={<BusyButton icon=… />}` is the button's.
  const withIcon = files.filter(({ text }) => /<PanelHeader\b(?:[^>{]|\{[^{}]*\})*?\sicon=/.test(text)).map(({ path }) => path);
  assert.deepEqual(withIcon.sort(), ["components/ui/service-card.tsx", "features/network/DpiDomains.tsx"]);
});

test("a card takes its look from panel.tsx", () => {
  assert.deepEqual(strays(/\b(rounded-\[14px\] border border-card-border bg-surface)/g, []).map((s) => s.split(":")[0]), ["components/ui/panel.tsx"]);
});

test("a busy button keeps its label; only the icon turns into the loader (BusyButton)", () => {
  // FetchArtwork counts the covers it has fetched in its label, on purpose.
  const swaps = files.flatMap(({ path, text }) =>
    [...text.matchAll(/<Button\b[^\n]*>\r?\n\s*\{([^{}?\n]+?) \? <VantaLoader[^>]*\/> : [^\n]*\}\r?\n\s*\{\1 \? /g)].map((m) => `${path}:${text.slice(0, m.index).split("\n").length}`),
  );
  assert.deepEqual(swaps.filter((s) => !s.startsWith("features/library/FetchArtwork.tsx")), []);
  const stripLabels = files.flatMap(({ path, text }) =>
    [...text.matchAll(/<StripAction\b[\s\S]*?\blabel=\{([^}]*)\}/g)].filter((m) => m[1].includes("?")).map((m) => `${path} ${m[1]}`),
  );
  assert.deepEqual(stripLabels, []);
});

test("the signature typeface stays in its signature places (docs/DESIGN.md)", () => {
  const PLACES = ["components/ui/empty-state.tsx"];
  const used = files.filter(({ text }) => /\bfont-signature\b|--display-font/.test(text)).map(({ path }) => path.replaceAll("\\", "/"));
  assert.deepEqual(used.sort(), PLACES);
});

test("a brush drawing takes its darkness from the five ink tones (docs/DESIGN.md)", () => {
  const loose = files.flatMap(({ path, text }) =>
    text.split("\n").flatMap((line, i) =>
      /<InkArt|<InkWash|inkMask\(|inkUrl\(/.test(line) && /\bopacity-(?:\d|\[)|opacity:\s*[\d.]/.test(line) ? [`${path}:${i + 1}`] : [],
    ),
  );
  assert.deepEqual(loose, []);
});

test("motion curves come from lib/motion.ts or the --ease-* tokens (docs/DESIGN.md)", () => {
  const code = readdirSync(SRC, { recursive: true })
    .map((path) => path.replaceAll("\\", "/"))
    .filter((path) => /\.(ts|tsx)$/.test(path) && path !== "lib/motion.ts")
    .map((path) => ({ path, text: readFileSync(new URL(path, SRC), "utf8") }));
  const raw = code.flatMap(({ path, text }) =>
    [...text.matchAll(/cubic-bezier\(|\bease(?:ing)?:\s*(?:\[|"(?!linear")[^"]*")/g)].map((m) => `${path}:${text.slice(0, m.index).split("\n").length} ${m[0]}`),
  );
  assert.deepEqual(raw, []);
  // CSS: only the token definitions, and the user's brush loader (`vl-*`), may write a curve.
  const css = readFileSync(new URL("index.css", SRC), "utf8").split("\n");
  const heads = [];
  const stray = [];
  css.forEach((line, i) => {
    if (/cubic-bezier\(/.test(line) && !/^\s*--ease-[\w-]+:/.test(line) && ![line, ...heads].some((h) => h.includes("vl-"))) stray.push(`index.css:${i + 1}`);
    for (const ch of line) if (ch === "{") heads.push(line); else if (ch === "}") heads.pop();
  });
  assert.deepEqual(stray, []);
});

test("a date or an 'x ago' is words, not a measurement: never in mono", () => {
  assert.deepEqual(strays(/\bnumeric\b[^\n]*\b(formatAgo|formatDate|formatDateTime|formatLastPlayed|formatRelative|formatMoment|dateFormat)\(/g, []), []);
});
