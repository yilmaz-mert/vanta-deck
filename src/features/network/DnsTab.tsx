import { CircleAlert, EthernetPort, Gauge, RotateCcw, ShieldCheck, TriangleAlert, Unplug, Wifi } from "lucide-react";
import type { ReactNode } from "react";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Field, Input } from "@/components/ui/input";
import { Panel } from "@/components/ui/panel";
import { Select } from "@/components/ui/select";
import { StatusDot, type StatusTone } from "@/components/ui/status-dot";
import { useT } from "@/i18n";
import type { DnsAdapter, DnsProfile, DnsProfileId, DnsState, DohMode, FamilyDns } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { alreadyApplied, type CustomForm, probeOf, shownAdapter, suggestedProfile } from "./dns-view";
import { applyDns, loadDns, probeDns, resetDns, useNetwork } from "./network-store";

/** DNS & DoH: what the adapter uses now, the providers, one button each way. */
export function DnsTab() {
  const t = useT();
  const dns = useNetwork((s) => s.dns);
  const loadError = useNetwork((s) => s.loadError);
  const picked = useNetwork((s) => s.adapter);

  if (dns === null) {
    return loadError === null ? (
      <p className="flex items-center gap-3 py-10 text-[13px] text-muted-foreground" role="status">
        <VantaLoader size={20} />
        {t.network.dns.loading}
      </p>
    ) : (
      <EmptyState icon={CircleAlert} title={t.network.dns.loadFailed} description={loadError}>
        <Button className="mt-5" onClick={() => void loadDns()}>
          {t.common.retry}
        </Button>
      </EmptyState>
    );
  }
  const adapter = shownAdapter(dns.adapters, picked);
  if (adapter === null) {
    return (
      <EmptyState icon={Unplug} title={t.network.dns.noAdapter} description={t.network.dns.noAdapterHint}>
        <Button className="mt-5" onClick={() => void loadDns()}>
          {t.network.refresh}
        </Button>
      </EmptyState>
    );
  }
  return (
    <div className="flex flex-col gap-5">
      <AdapterPanel dns={dns} adapter={adapter} />
      <Providers dns={dns} adapter={adapter} />
    </div>
  );
}

// ── What is in use now ────────────────────────────────────────────────────

const DOH_TONES: Record<DohMode, StatusTone> = { on: "ok", auto: "warn", off: "idle" };

function AdapterPanel({ dns, adapter }: { dns: DnsState; adapter: DnsAdapter }) {
  const t = useT().network.dns;
  const changing = useNetwork((s) => s.changing !== null);
  const pickAdapter = useNetwork((s) => s.pickAdapter);
  const Icon = adapter.kind === "wifi" ? Wifi : EthernetPort;
  const previous = adapter.previous ? [...adapter.previous.ipv4, ...adapter.previous.ipv6].join(", ") : null;

  return (
    <Panel className="px-5 py-4">
      <div className="grid gap-x-8 gap-y-4 @lg:grid-cols-2 @3xl:grid-cols-[minmax(200px,1.1fr)_1fr_1.3fr_1.1fr]">
        <Fact term={t.adapter}>
          {dns.adapters.length > 1 ? (
            <Select
              aria-label={t.adapter}
              value={adapter.interfaceGuid}
              disabled={changing}
              onValueChange={pickAdapter}
              options={dns.adapters.map((a) => ({ value: a.interfaceGuid, label: a.name }))}
            />
          ) : (
            <p className="flex items-center gap-2 text-[14px] font-medium text-foreground">
              <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden />
              <span className="truncate">{adapter.name}</span>
            </p>
          )}
          <p className="mt-1 truncate text-[12px] text-faint" title={adapter.description}>
            {adapter.description}
          </p>
        </Fact>
        <Fact term={t.ipv4}>
          <Servers family={adapter.ipv4} />
        </Fact>
        <Fact term={t.ipv6}>
          <Servers family={adapter.ipv6} />
        </Fact>
        <Fact term={t.encryption}>
          <p className="flex items-center gap-2 text-[13px] font-medium text-foreground">
            <StatusDot tone={DOH_TONES[adapter.doh]} />
            {t.doh[adapter.doh]}
          </p>
          <p className="mt-1 text-[12px] leading-relaxed text-muted-foreground">{t.dohHint[adapter.doh]}</p>
        </Fact>
      </div>
      {previous !== null ? <p className="mt-3 border-t border-hairline pt-3 text-[12px] text-faint">{t.previous(previous)}</p> : null}
      {!dns.dohSupported ? <p className="mt-3 border-t border-hairline pt-3 text-[12px] text-warning">{t.unsupported}</p> : null}
    </Panel>
  );
}

function Fact({ term, children }: { term: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <p className="mb-1.5 text-[12px] text-faint">{term}</p>
      {children}
    </div>
  );
}

function Servers({ family }: { family: FamilyDns }) {
  const t = useT().network.dns;
  if (family.servers.length === 0) return <p className="text-[13px] text-muted-foreground">{t.noServers}</p>;
  return (
    <>
      {family.servers.map((server) => (
        <p key={server} className="numeric text-[13px] leading-relaxed break-all text-foreground select-text">
          {server}
        </p>
      ))}
      <p className="text-[12px] text-faint">{family.automatic ? t.automatic : t.manual}</p>
    </>
  );
}

// ── The providers ─────────────────────────────────────────────────────────

function Providers({ dns, adapter }: { dns: DnsState; adapter: DnsAdapter }) {
  const t = useT().network.dns;
  const picked = useNetwork((s) => s.profile);
  const changing = useNetwork((s) => s.changing);
  const probing = useNetwork((s) => s.probing);
  const warning = useNetwork((s) => s.warning);
  const selected = picked ?? suggestedProfile(dns, adapter);
  // Every preset has both families and DoH; what a custom one has is up to the form.
  const complete = dns.dohSupported && selected !== "custom";
  const nothingToDo = alreadyApplied(dns, adapter, selected);
  const profiles: ReadonlyArray<{ id: DnsProfileId; profile: DnsProfile | null }> = [
    ...dns.presets.map((profile) => ({ id: profile.id, profile })),
    { id: "custom", profile: dns.custom },
  ];

  return (
    <section aria-labelledby="dns-providers">
      <div className="flex min-h-8 items-center justify-between gap-4">
        <h2 id="dns-providers" className="text-[14px] font-medium text-foreground">
          {t.providers}
        </h2>
        <Button size="sm" disabled={probing} title={t.probeHint} onClick={() => void probeDns()}>
          {probing ? <VantaLoader size={16} tone="mono" /> : <Gauge aria-hidden />}
          {probing ? t.probing : t.probe}
        </Button>
      </div>

      <div role="radiogroup" aria-labelledby="dns-providers" className="mt-3 grid gap-3 @lg:grid-cols-2 @3xl:grid-cols-3">
        {profiles.map(({ id, profile }) => (
          <ProviderCard key={id} id={id} profile={profile} checked={selected === id} inUse={adapter.profile === id} disabled={changing !== null} />
        ))}
      </div>

      {selected === "custom" ? <CustomFields disabled={changing !== null} /> : null}

      <div className="mt-4 flex flex-wrap items-center gap-x-3 gap-y-2.5">
        <Button
          variant="primary"
          disabled={changing !== null || nothingToDo}
          title={nothingToDo ? t.alreadyApplied : undefined}
          onClick={() => void applyDns(adapter.interfaceIndex, selected)}
        >
          {changing === "apply" ? <VantaLoader size={16} tone="mono" /> : <ShieldCheck aria-hidden />}
          {changing === "apply" ? t.applying : complete ? t.apply : t.applyPlain}
        </Button>
        <Button disabled={changing !== null || (adapter.ipv4.automatic && adapter.ipv6.automatic)} onClick={() => void resetDns(adapter.interfaceIndex)}>
          {changing === "reset" ? <VantaLoader size={16} tone="mono" /> : <RotateCcw aria-hidden />}
          {changing === "reset" ? t.resetting : t.reset}
        </Button>
        <p className="text-[12px] text-faint">{t.elevationNote}</p>
      </div>

      {warning !== null ? (
        <p role="alert" className="mt-4 flex items-start gap-2.5 rounded-[14px] border border-warning/40 px-4 py-3 text-[13px] leading-relaxed text-foreground">
          <TriangleAlert className="mt-[3px] size-4 shrink-0 text-warning" aria-hidden />
          {t.warnings[warning]}
        </p>
      ) : null}
    </section>
  );
}

function ProviderCard({
  id,
  profile,
  checked,
  inUse,
  disabled,
}: {
  id: DnsProfileId;
  /** `null` = the custom one, not filled in yet. */
  profile: DnsProfile | null;
  checked: boolean;
  inUse: boolean;
  disabled: boolean;
}) {
  const t = useT().network.dns;
  const pick = useNetwork((s) => s.pickProfile);
  return (
    <label
      className={cn(
        "card-edge flex min-w-0 flex-col rounded-[14px] border bg-surface px-4 py-3.5 transition-colors duration-150",
        "has-focus-visible:ring-2 has-focus-visible:ring-ring",
        disabled ? "cursor-not-allowed opacity-60" : "cursor-pointer",
        checked ? "border-brand" : "border-card-border hover:border-hairline-strong",
      )}
    >
      <input type="radio" name="dns-provider" className="sr-only" checked={checked} disabled={disabled} onChange={() => pick(id)} />
      <span className="flex min-h-6 items-center gap-2">
        <span className="truncate text-[14px] font-medium text-foreground">{t.profiles[id].name}</span>
        {inUse ? <span className="rounded-md border border-hairline bg-elevated px-1.5 py-0.5 text-[11px] font-medium whitespace-nowrap text-foreground">{t.inUse}</span> : null}
        <Latency id={id} />
      </span>
      <span className="mt-1 text-[13px] leading-relaxed text-muted-foreground">{t.profiles[id].text}</span>
      {profile ? (
        <span className="numeric mt-2 truncate text-[12px] text-faint" title={[...profile.ipv4, ...profile.ipv6].join("\n")}>
          {profile.ipv4.join(" · ")}
        </span>
      ) : null}
    </label>
  );
}

function Latency({ id }: { id: DnsProfileId }) {
  const t = useT().network.dns;
  const report = useNetwork((s) => s.probe);
  const probe = probeOf(report, id);
  if (probe === undefined) return null;
  if (probe === "unreachable") return <span className="ml-auto text-[12px] whitespace-nowrap text-faint">{t.unreachable}</span>;
  return (
    <span className="ml-auto flex shrink-0 items-center gap-2">
      {probe.fastest ? (
        <span className="rounded-md border border-brand-alt/25 bg-brand-alt/[0.07] px-1.5 py-0.5 text-[11px] font-medium whitespace-nowrap text-foreground">{t.fastest}</span>
      ) : null}
      <span className="numeric text-[13px] text-foreground" aria-label={t.latency(probe.ms)}>
        {probe.ms} ms
      </span>
    </span>
  );
}

// ── The user's own servers ────────────────────────────────────────────────

function CustomFields({ disabled }: { disabled: boolean }) {
  const t = useT().network.dns.custom;
  const form = useNetwork((s) => s.form);
  const error = useNetwork((s) => s.formError);
  const edit = useNetwork((s) => s.editForm);
  const problem = (field: "ipv4" | "ipv6" | "doh") => (error?.field === field ? error.message : null);
  const input = (key: keyof CustomForm, placeholder: string, invalid: boolean) => (
    <Input
      id={`dns-${key}`}
      className="numeric"
      value={form[key]}
      placeholder={placeholder}
      disabled={disabled}
      maxLength={255}
      spellCheck={false}
      autoComplete="off"
      aria-invalid={invalid || undefined}
      onChange={(e) => edit({ [key]: e.target.value })}
    />
  );

  return (
    <Panel className="mt-3 px-5 py-4" aria-label={t.title}>
      <div className="grid gap-x-4 gap-y-3.5 @3xl:grid-cols-2">
        <Field id="dns-ipv4" label={t.ipv4} error={problem("ipv4")}>
          {input("ipv4", "45.90.28.0", problem("ipv4") !== null)}
        </Field>
        <Field id="dns-ipv4Second" label={t.ipv4Second}>
          {input("ipv4Second", "45.90.30.0", problem("ipv4") !== null)}
        </Field>
        <Field id="dns-ipv6" label={t.ipv6} hint={t.ipv6Hint} error={problem("ipv6")}>
          {input("ipv6", "2a07:a8c0::", problem("ipv6") !== null)}
        </Field>
        <Field id="dns-ipv6Second" label={t.ipv6Second}>
          {input("ipv6Second", "2a07:a8c1::", problem("ipv6") !== null)}
        </Field>
        <Field id="dns-doh" label={t.doh} hint={t.dohHint} error={problem("doh")} className="@3xl:col-span-2">
          {input("doh", "https://dns.nextdns.io/abc123", problem("doh") !== null)}
        </Field>
      </div>
    </Panel>
  );
}
