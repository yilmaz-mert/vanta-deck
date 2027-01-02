// Run with `pnpm test`: the DNS tab's rules and the Phase 3 words in both languages.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { alreadyApplied, customInput, EMPTY_FORM, formOf, probeOf, refusedField, shownAdapter, suggestedProfile } from "../src/features/network/dns-view.ts";
import { en } from "../src/i18n/en/index.ts";
import { tr } from "../src/i18n/tr/index.ts";

const adapter = (guid, profile = null) => ({ interfaceGuid: guid, profile });
const state = (adapters, selected = "cloudflare") => ({ adapters, selected, custom: null, presets: [], dohSupported: true });

test("the picked adapter stays picked until it is gone", () => {
  const [ethernet, wifi] = [adapter("{E}"), adapter("{W}")];
  assert.equal(shownAdapter([ethernet, wifi], null), ethernet);
  assert.equal(shownAdapter([ethernet, wifi], "{W}"), wifi);
  assert.equal(shownAdapter([ethernet], "{W}"), ethernet, "unplugged: the first one");
  assert.equal(shownAdapter([], "{W}"), null);
});

test("the card marked first is what the adapter uses, else what was applied last", () => {
  const using = adapter("{E}", "quad9");
  assert.equal(suggestedProfile(state([using], "google"), using), "quad9");
  assert.equal(suggestedProfile(state([adapter("{E}")], "google"), adapter("{E}")), "google");
  assert.equal(suggestedProfile(state([]), null), "cloudflare");
});

test("a provider in use can be applied again only while something is missing", () => {
  const preset = { id: "quad9", ipv4: ["9.9.9.9", "149.112.112.112"], ipv6: ["2620:fe::fe"], dohTemplate: "https://dns.quad9.net/dns-query" };
  const using = (over = {}) => ({ ...adapter("{E}", "quad9"), doh: "on", ipv4: { servers: ["149.112.112.112", "9.9.9.9"] }, ipv6: { servers: ["2620:fe::fe"] }, ...over });
  const dns = { ...state([]), presets: [preset] };
  assert.equal(alreadyApplied(dns, using(), "quad9"), true);
  assert.equal(alreadyApplied(dns, using({ doh: "auto" }), "quad9"), false, "may still go out unencrypted");
  assert.equal(alreadyApplied(dns, using({ ipv6: { servers: ["fe80::1"] } }), "quad9"), false, "IPv6 still asks the router");
  assert.equal(alreadyApplied(dns, using(), "google"), false);
  assert.equal(alreadyApplied(dns, using(), "custom"), false);
});

test("the custom form sends only what is filled in", () => {
  assert.deepEqual(customInput(EMPTY_FORM), { ipv4: [], ipv6: [], dohTemplate: null });
  const form = { ipv4: " 45.90.28.10 ", ipv4Second: " ", ipv6: "", ipv6Second: "2a07:a8c1::1", doh: " https://dns.nextdns.io/ab12 " };
  assert.deepEqual(customInput(form), { ipv4: ["45.90.28.10"], ipv6: ["2a07:a8c1::1"], dohTemplate: "https://dns.nextdns.io/ab12" });
});

test("a stored custom profile comes back into the form", () => {
  const stored = { id: "custom", ipv4: ["45.90.28.10"], ipv6: ["2a07:a8c0::1", "2a07:a8c1::1"], dohTemplate: null };
  const form = formOf(stored);
  assert.deepEqual(form, { ipv4: "45.90.28.10", ipv4Second: "", ipv6: "2a07:a8c0::1", ipv6Second: "2a07:a8c1::1", doh: "" });
  assert.deepEqual(customInput(form), { ipv4: stored.ipv4, ipv6: stored.ipv6, dohTemplate: null });
  assert.equal(formOf(null), EMPTY_FORM);
});

test("a refusal goes to the field it is about", () => {
  assert.equal(refusedField("dns.ipv4"), "ipv4");
  assert.equal(refusedField("dns.ipv6"), "ipv6");
  assert.equal(refusedField("dns.template"), "doh");
  assert.equal(refusedField("dns.failed"), null);
  assert.equal(refusedField(undefined), null);
});

test("speed test badges: milliseconds, the fastest, no answer, not measured", () => {
  const report = {
    results: [
      { profile: "cloudflare", latencyMs: 10, error: null },
      { profile: "google", latencyMs: 17, error: null },
      { profile: "quad9", latencyMs: null, error: { code: "net.connect", params: {} } },
    ],
    fastest: "cloudflare",
  };
  assert.deepEqual(probeOf(report, "cloudflare"), { ms: 10, fastest: true });
  assert.deepEqual(probeOf(report, "google"), { ms: 17, fastest: false });
  assert.equal(probeOf(report, "quad9"), "unreachable");
  assert.equal(probeOf(report, "custom"), undefined);
  assert.equal(probeOf(null, "cloudflare"), undefined);
});

test("every provider, state and warning has a text in both languages", () => {
  for (const { network } of [tr, en]) {
    for (const id of ["cloudflare", "cloudflare_malware", "quad9", "adguard", "google", "custom"]) assert.ok(network.dns.profiles[id].name && network.dns.profiles[id].text, id);
    for (const s of ["notInstalled", "stopped", "needsElevation", "running", "error"]) assert.ok(network.states[s], s);
    for (const mode of ["on", "auto", "off"]) assert.ok(network.dns.doh[mode] && network.dns.dohHint[mode], mode);
  }
  // The sidebar: plain groups, no roadmap phases.
  assert.deepEqual([tr.shell.groups, en.shell.groups], [{ games: "Oyunlar", watching: "İzleme", system: "Sistem" }, { games: "Games", watching: "Watching", system: "System" }]);
  const nav = readFileSync(new URL("../src/app/navigation.ts", import.meta.url), "utf8").split("NAV_GROUPS")[1] ?? "";
  const order = [...nav.matchAll(/\bid: "([a-z-]+)"/g)].map((m) => m[1]);
  assert.deepEqual(order, ["top", "overview", "downloads", "games", "library", "cloud-save", "catalog", "watching", "media", "watch-catalog", "system", "hardware", "network", "maintenance"]);
  assert.deepEqual([tr.shell.pages.network, tr.shell.pages.hardware], ["Ağ", "Donanım & Fanlar"]);
  assert.deepEqual([en.shell.pages.network, en.shell.pages.hardware], ["Network", "Hardware & Fans"]);
});
