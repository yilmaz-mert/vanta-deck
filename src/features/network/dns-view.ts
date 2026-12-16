/**
 * Pure rules of the DNS tab: which adapter and profile are shown, what the
 * custom form sends, where a refusal belongs. No Tauri or React import, so
 * `pnpm test` loads it (`scripts/network.test.mjs`). Rust checks every
 * address again and is the authority.
 */
import type { CustomDnsInput, DnsAdapter, DnsProfile, DnsProfileId, DnsState, ProbeReport } from "@/lib/tauri";

/** The custom profile as typed. */
export interface CustomForm {
  ipv4: string;
  ipv4Second: string;
  ipv6: string;
  ipv6Second: string;
  doh: string;
}

export const EMPTY_FORM: CustomForm = { ipv4: "", ipv4Second: "", ipv6: "", ipv6Second: "", doh: "" };

/** The adapter to show: the one picked while it is still connected, else the first (Windows' preferred). */
export function shownAdapter(adapters: readonly DnsAdapter[], picked: string | null): DnsAdapter | null {
  return adapters.find((a) => a.interfaceGuid === picked) ?? adapters[0] ?? null;
}

/** The card marked before the user picks one: what the adapter uses, else what was applied last. */
export function suggestedProfile(state: DnsState, adapter: DnsAdapter | null): DnsProfileId {
  return adapter?.profile ?? state.selected;
}

/**
 * Whether applying the provider would change nothing: both families are on it
 * and every address is encrypted. `adapter.profile` alone does not say so, it
 * looks at IPv4 only. The custom one can always be applied, its form may differ.
 */
export function alreadyApplied(state: DnsState, adapter: DnsAdapter, id: DnsProfileId): boolean {
  const preset = state.presets.find((p) => p.id === id);
  const same = (wanted: readonly string[], used: readonly string[]) => wanted.length === used.length && wanted.every((ip) => used.includes(ip));
  return preset !== undefined && adapter.doh === "on" && same(preset.ipv4, adapter.ipv4.servers) && same(preset.ipv6, adapter.ipv6.servers);
}

/** The stored custom profile, to go on editing it. */
export function formOf(custom: DnsProfile | null): CustomForm {
  if (custom === null) return EMPTY_FORM;
  return {
    ipv4: custom.ipv4[0] ?? "",
    ipv4Second: custom.ipv4[1] ?? "",
    ipv6: custom.ipv6[0] ?? "",
    ipv6Second: custom.ipv6[1] ?? "",
    doh: custom.dohTemplate ?? "",
  };
}

/** What is sent for the form: blank fields left out. */
export function customInput(form: CustomForm): CustomDnsInput {
  const filled = (...fields: string[]) => fields.map((f) => f.trim()).filter((f) => f !== "");
  return {
    ipv4: filled(form.ipv4, form.ipv4Second),
    ipv6: filled(form.ipv6, form.ipv6Second),
    dohTemplate: form.doh.trim() === "" ? null : form.doh.trim(),
  };
}

/** The form field a coded refusal is about; `null` = not about the form. */
export function refusedField(code: string | undefined): "ipv4" | "ipv6" | "doh" | null {
  switch (code) {
    case "dns.ipv4":
      return "ipv4";
    case "dns.ipv6":
      return "ipv6";
    case "dns.template":
      return "doh";
    default:
      return null;
  }
}

/** A provider's speed test result; `undefined` = not measured. */
export function probeOf(report: ProbeReport | null, id: DnsProfileId): { ms: number; fastest: boolean } | "unreachable" | undefined {
  const result = report?.results.find((r) => r.profile === id);
  if (!result) return undefined;
  return result.latencyMs === null ? "unreachable" : { ms: result.latencyMs, fastest: report?.fastest === id };
}
