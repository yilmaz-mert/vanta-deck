// A game's own tone on its page (Step D5): painted as it is, nudged to the nearest safe tone, or left to the app's accent.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { avoided, colorsOn, judge, stageOf, toHex } from "../src/lib/accent-space.ts";
import { distance } from "../src/lib/contrast.ts";
import { gameAccent, STILL_ITS_OWN } from "../src/lib/game-tone.ts";

const css = readFileSync(new URL("../src/index.css", import.meta.url), "utf8").replaceAll("\r", "");
const STAGES = [...css.matchAll(/\[data-palette="([\w-]+)"\] \{\n {2}color-scheme: (\w+);([^}]*)\}/g)].map(([, name, scheme, body]) => {
  const token = (key) => new RegExp(`--${key}: (#\\w{6});`).exec(body)?.[1];
  return { name, ...stageOf({ surfaces: ["canvas", "surface", "elevated"].map(token), dark: scheme === "dark", warning: token("warning"), destructive: token("destructive"), own: token("brand") }) };
});

// Tones as the Rust finder gives them (`artwork::tone_lch`): lightness 0.45–0.72, chroma from 0.06.
const TONES = [];
for (let h = 0; h < 360; h += 20) for (const l of [0.45, 0.58, 0.72]) for (const c of [0.06, 0.12]) TONES.push(toHex({ l, c, h }));

test("every palette is read", () => assert.equal(STAGES.length, 14));

test("a game without a tone keeps the app's accent", () => {
  for (const stage of STAGES) for (const tone of [null, undefined, "", "red", "#12345", "#1234567", "rgb(1, 2, 3)"]) {
    assert.equal(gameAccent(tone, stage), null, `${stage.name} ${tone}`);
  }
});

test("a tone the engine paints well is painted as it is", () => {
  for (const stage of STAGES) for (const tone of TONES) {
    if (avoided(judge(tone, stage).verdict)) continue;
    assert.equal(gameAccent(tone, stage), tone, `${stage.name} ${tone}`);
    assert.equal(gameAccent(tone.toUpperCase(), stage), tone, `${stage.name} ${tone} in capitals`);
  }
});

test("what is painted never reads as the warning or the error, nor melts into the card", () => {
  for (const stage of STAGES) for (const tone of TONES) {
    const accent = gameAccent(tone, stage);
    if (accent === null) continue;
    assert.ok(!avoided(judge(accent, stage).verdict), `${stage.name} ${tone} -> ${accent}`);
  }
});

test("a nudged tone still looks like the game's own; one that would not is left to the app's accent", () => {
  let nudged = 0;
  let left = 0;
  for (const stage of STAGES) for (const tone of TONES) {
    if (!avoided(judge(tone, stage).verdict)) continue;
    const accent = gameAccent(tone, stage);
    assert.notEqual(accent, tone, `${stage.name} ${tone}`);
    if (accent === null) left++;
    else {
      nudged++;
      const moved = distance(colorsOn(accent, stage).fill, colorsOn(tone, stage).fill);
      assert.ok(moved <= STILL_ITS_OWN, `${stage.name} ${tone} -> ${accent}: ${moved.toFixed(1)}`);
    }
  }
  assert.ok(nudged > 0 && left > 0, `nudged ${nudged}, left ${left}`);
});

test("the warning and error colours themselves are never a page's accent", () => {
  for (const stage of STAGES) for (const status of [stage.warning, stage.destructive]) {
    if (!avoided(judge(status, stage).verdict)) continue;
    assert.notEqual(gameAccent(status, stage), status.toLowerCase(), `${stage.name} ${status}`);
  }
});
