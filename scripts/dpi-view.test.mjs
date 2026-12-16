// Run with `pnpm test`: the DPI tab's rules and its words in both languages.
import assert from "node:assert/strict";
import { test } from "node:test";
import { advice, canRepair, DPI_PROFILES, domainOf, dpiDiagnosis, merge, resultOf, strips, WINDIVERT_VERSION } from "../src/features/network/dpi-view.ts";
import { en } from "../src/i18n/en/index.ts";
import { tr } from "../src/i18n/tr/index.ts";

const list = () => ({ builtin: [{ id: "discord", domains: [{ domain: "discord.com", enabled: true }] }], own: [] });
const state = (patch = {}) => ({
  status: { state: "running" },
  activeProfile: "turkey_balanced",
  counters: { startedAt: 1, handled: 5, excluded: 2, learned: 0 },
  warning: null,
  settings: { profile: "turkey_balanced", scopeMode: "list_only", autoLearn: true, quicDrop: false, discordUdpVoice: false, startOnBoot: false },
  heldByRule: false,
  autoLearned: [],
  include: list(),
  exclude: list(),
  conflictingProcesses: [],
  dohActive: true,
  serviceVersion: "0.1.0",
  updateAvailable: false,
  filesMissing: false,
  ...patch,
});

test("strips: only what is true, the most pressing first", () => {
  assert.deepEqual(strips(state()), []);
  assert.deepEqual(strips(state({ dohActive: null })), [], "not known yet is no alarm");
  const all = { dohActive: false, conflictingProcesses: ["breeze-flow"], heldByRule: true, filesMissing: true, updateAvailable: true };
  assert.deepEqual(strips(state(all)), ["repair", "doh", "conflict", "held"], "a repair updates too");
  assert.deepEqual(strips(state({ updateAvailable: true })), ["update"]);
  assert.deepEqual(strips(state({ status: { state: "needsElevation" } })), ["repair"]);
  assert.deepEqual(strips(state({ ...all, status: { state: "notInstalled" } })), [], "nothing to warn about without it");
});

test("a pasted address becomes its domain", () => {
  for (const [typed, domain] of [
    ["ornek.com", "ornek.com"],
    ["  https://www.Ornek.com/sayfa?x=1#y ", "ornek.com"],
    ["*.ornek.com", "ornek.com"],
    ["ornek.com:8443/yol", "ornek.com"],
    ["cdn.ornek.com.", "cdn.ornek.com"],
    ["www.com", "www.com"],
  ]) {
    assert.equal(domainOf(typed), domain, typed);
  }
  assert.match(domainOf("şarkı.com") ?? "", /^xn--[a-z0-9-]+\.com$/, "Rust takes only ASCII names");
  for (const typed of ["", "   ", "ornek", "10.0.0.1", "http://[::1]/", "iki ad.com", "https://"]) assert.equal(domainOf(typed), null, typed);
});

test("the search suggests a change only when another profile won", () => {
  const trials = [{ profile: "turkey_balanced", results: [{ target: "discord", latencyMs: 90, error: null }] }];
  assert.deepEqual(advice({ trials, best: null }, "turkey_balanced"), { kind: "none" });
  assert.deepEqual(advice({ trials, best: "turkey_balanced" }, "turkey_balanced"), { kind: "stay" });
  assert.deepEqual(advice({ trials, best: "turkey_disorder" }, "turkey_balanced"), { kind: "change", to: "turkey_disorder" });
  assert.equal(resultOf(trials[0].results, "discord")?.latencyMs, 90);
  assert.equal(resultOf(trials[0].results, "steam"), null);
});

test("a poll keeps what did not change", () => {
  const before = state();
  assert.equal(merge(null, before), before);
  assert.equal(merge(before, state()), before, "nothing new: the very same object, nothing is drawn again");
  const after = merge(before, state({ counters: { startedAt: 1, handled: 6, excluded: 2, learned: 0 } }));
  assert.equal(after.counters.handled, 6);
  assert.ok(after !== before && after.exclude === before.exclude && after.settings === before.settings);
});

test("repair is offered where installing again can help", () => {
  for (const code of ["dpi.denied", "dpi.antivirus", "dpi.driverMissing", "dpi.configNotWritten"]) assert.ok(canRepair(code), code);
  for (const code of ["dpi.conflict", "dpi.timeout", "dpi.domainInvalid", undefined]) assert.ok(!canRepair(code), String(code));
});

test("the copied diagnosis names no site", () => {
  const learned = [{ domain: "gizli.example", learnedAt: 1, reason: "tcp_reset" }];
  const text = dpiDiagnosis("0.1.0", state({ autoLearned: learned, include: { ...list(), own: ["benim.example"] }, conflictingProcesses: ["winws"], dohActive: null, activeProfile: "turkey_minimal", warning: { code: "dpi.driverBlocked", params: {} } }));
  for (const part of ["VantaDeckDpi: running", "version: 0.1.0", `WinDivert: ${WINDIVERT_VERSION}`, "profile: turkey_balanced, in force: turkey_minimal", "on: autoLearn", "dpi.driverBlocked", "encrypted DNS: unknown", "other tools: winws", "5 handled, 2 left alone", "learned: 1"]) {
    assert.ok(text.includes(part), `${part}\n${text}`);
  }
  for (const site of ["gizli", "benim", "discord.com"]) assert.ok(!text.includes(site), site);
});

test("profiles, groups, reasons and switches have a text in both languages", () => {
  for (const { network, errors } of [tr, en]) {
    const { dpi } = network;
    for (const id of DPI_PROFILES) assert.ok(dpi.profiles[id].name && dpi.profiles[id].text, id);
    for (const id of ["discord", "public", "banks", "games", "windows"]) assert.ok(dpi.lists.groups[id], id);
    for (const reason of ["tcp_reset", "no_answer"]) assert.ok(dpi.lists.learned.reasons[reason], reason);
    for (const scope of ["list_only", "all_except_excluded"]) assert.ok(dpi.settings.scopes[scope] && dpi.settings.scopeHints[scope], scope);
    assert.match(dpi.setup.points.join(" "), /vanta-dpi-service.*WinDivert-2\.2\.2-A.*SHA-256.*%ProgramFiles%\\Vanta Deck\\dpi\\.*0 RAM \/ 0 CPU/);
    for (const text of [errors.dpi.antivirus, errors.dpi.driverBlocked, dpi.strips.repair]) assert.ok(text.includes("%ProgramFiles%\\Vanta Deck\\dpi\\"), text);
    assert.ok(dpi.strips.conflict("winws").includes("winws"));
  }
  assert.equal(tr.network.dpi.lists.learned.reasons.tcp_reset, "Bağlantı sıfırlandı");
  assert.equal(tr.network.dpi.counters.handled, "İşlenen bağlantı", "a handled connection is not an opened site");
});
