import { Check, CircleAlert, Download, Gauge, Play, RefreshCw, Search, ShieldCheck, SlidersHorizontal, Square, Trash2, TriangleAlert, X } from "lucide-react";
import { type ReactNode, useId } from "react";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { SERVICE_TONES } from "@/components/network/DpiBadge";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Segmented } from "@/components/ui/segmented";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { formatCount, useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import type { DpiAccessResult, DpiProfileId, DpiSettings, DpiState } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { DomainLists } from "./DpiDomains";
import { changeSettings, findBestProfile, installDpi, loadDpi, startDpi, stopDpi, testAccess, uninstallDpi, useDpi, useLiveDpi } from "./dpi-store";
import { advice, DPI_PROFILES, type DpiStrip, resultOf, strips } from "./dpi-view";
import { useNetwork } from "./network-store";

/** The DPI engine: what it is until it is installed, then its controls, settings and lists. */
export function DpiTab() {
  const m = useT();
  const t = m.network.dpi;
  useLiveDpi();
  const state = useDpi((s) => s.state);
  const loadError = useDpi((s) => s.loadError);

  if (state === null) {
    return loadError === null ? (
      <p className="flex items-center gap-3 py-10 text-[13px] text-muted-foreground" role="status">
        <VantaLoader size={20} />
        {t.loading}
      </p>
    ) : (
      <EmptyState icon={CircleAlert} title={t.loadFailed} description={loadError}>
        <Button className="mt-5" onClick={() => void loadDpi()}>
          {m.common.retry}
        </Button>
      </EmptyState>
    );
  }
  if (state.status.state === "notInstalled") return <SetupCard />;
  return (
    <div className="flex flex-col gap-4">
      <StatusPanel state={state} />
      <Failure />
      {strips(state).map((id) => (
        <StateStrip key={id} id={id} others={state.conflictingProcesses} />
      ))}
      <SettingsPanel settings={state.settings} activeProfile={state.activeProfile} />
      <DomainLists learned={state.autoLearned} include={state.include} exclude={state.exclude} autoLearn={state.settings.autoLearn} />
      <RemovePanel />
      <ConflictDialog others={state.conflictingProcesses} />
    </div>
  );
}

// ── Not installed ─────────────────────────────────────────────────────────

function SetupCard() {
  const t = useT().network.dpi;
  const installing = useDpi((s) => s.busy === "install");
  return (
    <div className="flex max-w-[760px] flex-col gap-4">
      <Panel>
        <PanelHeader icon={ShieldCheck} title={t.title} />
        <div className="px-5 pt-1 pb-5">
          <p className="max-w-[68ch] text-[14px] leading-relaxed text-foreground">{t.summary}</p>
          <ul className="mt-4 flex flex-col gap-2.5">
            {t.setup.points.map((point) => (
              <li key={point} className="flex max-w-[72ch] gap-2.5 text-[13px] leading-relaxed text-muted-foreground">
                <Check className="mt-[3px] size-4 shrink-0 text-faint" strokeWidth={1.75} aria-hidden />
                {point}
              </li>
            ))}
          </ul>
          <div className="mt-5 flex flex-wrap items-center gap-x-4 gap-y-2.5 border-t border-hairline pt-4">
            <Button variant="primary" disabled={installing} onClick={() => void installDpi()}>
              {installing ? <VantaLoader size={16} tone="mono" /> : <Download aria-hidden />}
              {installing ? t.setup.installing : t.setup.install}
            </Button>
            <p className="max-w-[52ch] text-[12px] leading-relaxed text-faint">{t.setup.note}</p>
          </div>
        </div>
      </Panel>
      <Failure />
    </div>
  );
}

// ── Status and controls ───────────────────────────────────────────────────

function StatusPanel({ state }: { state: DpiState }) {
  const m = useT();
  const t = m.network.dpi;
  const busy = useDpi((s) => s.busy);
  const access = useDpi((s) => s.access);
  const search = useDpi((s) => s.search);
  const { status, counters } = state;
  const running = status.state === "running";
  const problem =
    status.state === "error"
      ? describeError(status.message, { code: status.code, params: {} }, m)
      : state.warning !== null
        ? describeError(state.warning.code, state.warning, m)
        : null;

  return (
    <Panel className="px-5 py-4">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
        <div className="min-w-0 flex-1" role="status">
          <p className="flex items-center gap-2.5 text-[14px] font-medium text-foreground">
            <StatusDot tone={SERVICE_TONES[status.state]} />
            {t.title}: {m.network.states[status.state]}
          </p>
          <p className="mt-1 text-[12px] text-muted-foreground">
            {running ? t.status.running(t.profiles[state.activeProfile ?? state.settings.profile].name) : t.status.stopped}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" disabled={busy !== null} title={t.test.hint} onClick={() => void testAccess()}>
            {busy === "test" ? <VantaLoader size={16} tone="mono" /> : <Gauge aria-hidden />}
            {busy === "test" ? t.test.running : t.test.run}
          </Button>
          <Button size="sm" disabled={busy !== null || !running} title={running ? t.search.hint : t.search.needsRunning} onClick={() => void findBestProfile()}>
            {busy === "search" ? <VantaLoader size={16} tone="mono" /> : <Search aria-hidden />}
            {busy === "search" ? t.search.running : t.search.run}
          </Button>
          {running ? (
            <Button size="sm" disabled={busy !== null} onClick={() => void stopDpi()}>
              {busy === "stop" ? <VantaLoader size={16} tone="mono" /> : <Square aria-hidden />}
              {busy === "stop" ? t.stopping : t.stop}
            </Button>
          ) : (
            <Button size="sm" variant="primary" disabled={busy !== null} onClick={() => void startDpi()}>
              {busy === "start" ? <VantaLoader size={16} tone="mono" /> : <Play aria-hidden />}
              {busy === "start" ? t.starting : t.start}
            </Button>
          )}
        </div>
      </div>

      {problem !== null ? (
        <p role="alert" className="mt-3 text-[13px] leading-relaxed text-destructive">
          {problem}
        </p>
      ) : null}

      <dl className="mt-4 grid grid-cols-3 gap-x-6 border-t border-hairline pt-4">
        <Counter term={t.counters.handled} hint={t.counters.handledHint} value={counters?.handled ?? null} />
        <Counter term={t.counters.excluded} hint={t.counters.excludedHint} value={counters?.excluded ?? null} />
        <Counter term={t.counters.learned} hint={t.counters.learnedHint} value={counters?.learned ?? state.autoLearned.length} />
      </dl>

      <div aria-live="polite">
        {busy === "search" ? <p className="mt-4 border-t border-hairline pt-3.5 text-[12px] text-muted-foreground">{t.search.progress}</p> : null}
        {access !== null ? (
          <div className="mt-4 flex items-start gap-3 border-t border-hairline pt-2.5 text-[13px]">
            <div className="flex min-h-8 min-w-0 flex-1 flex-wrap items-center gap-x-6 gap-y-1.5">
              <span className="text-[12px] text-faint">{access.engineRunning ? t.test.withEngine : t.test.withoutEngine}</span>
              {access.results.map((r) => (
                <span key={r.target} className="flex items-baseline gap-2">
                  <span className="text-muted-foreground">{t.targets[r.target]}</span>
                  <AccessValue result={r} />
                </span>
              ))}
            </div>
            <DismissResult />
          </div>
        ) : null}
        {search !== null ? <SearchResult state={state} /> : null}
      </div>
    </Panel>
  );
}

function Counter({ term, hint, value }: { term: string; hint: string; value: number | null }) {
  return (
    <div className="min-w-0" title={hint}>
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="numeric mt-1 truncate text-[20px] leading-none font-semibold tracking-[-0.02em] text-foreground">{value === null ? "—" : formatCount(value)}</dd>
    </div>
  );
}

function DismissResult() {
  const label = useT().network.dpi.test.dismiss;
  const dismiss = useDpi((s) => s.dismissResult);
  return (
    <Button variant="ghost" size="icon" className="-mr-2 shrink-0" aria-label={label} title={label} onClick={dismiss}>
      <X aria-hidden />
    </Button>
  );
}

function AccessValue({ result }: { result: DpiAccessResult | null }) {
  const m = useT();
  if (result === null) return <span className="text-faint">—</span>;
  if (result.latencyMs !== null) return <span className="numeric text-foreground">{result.latencyMs} ms</span>;
  return (
    <span className="text-destructive" title={result.error ? describeError(m.network.dpi.test.closed, result.error, m) : undefined}>
      {m.network.dpi.test.closed}
    </span>
  );
}

function SearchResult({ state }: { state: DpiState }) {
  const t = useT().network.dpi;
  const search = useDpi((s) => s.search);
  const busy = useDpi((s) => s.busy !== null);
  if (search === null) return null;
  const found = advice(search, state.settings.profile);
  return (
    <div className="relative mt-4 border-t border-hairline pt-3.5">
      <div className="absolute top-2.5 right-0">
        <DismissResult />
      </div>
      <table className="w-[calc(100%-2.5rem)] max-w-[560px] text-left text-[13px]">
        <thead className="text-[12px] text-faint">
          <tr>
            <th className="pb-1.5 font-normal">{t.settings.profile}</th>
            <th className="pb-1.5 font-normal">{t.targets.discord}</th>
            <th className="pb-1.5 font-normal">{t.targets.steam}</th>
          </tr>
        </thead>
        <tbody>
          {search.trials.map((trial) => (
            <tr key={trial.profile}>
              <td className={cn("py-1 pr-4", trial.profile === search.best ? "font-medium text-foreground" : "text-muted-foreground")}>{t.profiles[trial.profile].name}</td>
              <td className="py-1 pr-4">
                <AccessValue result={resultOf(trial.results, "discord")} />
              </td>
              <td className="py-1">
                <AccessValue result={resultOf(trial.results, "steam")} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <div className="mt-3 flex flex-wrap items-center gap-3 text-[13px] text-foreground">
        <p>{found.kind === "none" ? t.search.none : found.kind === "stay" ? t.search.stay : t.search.better(t.profiles[found.to].name)}</p>
        {found.kind === "change" ? (
          <Button size="sm" variant="primary" disabled={busy} onClick={() => void changeSettings({ profile: found.to })}>
            {t.search.use}
          </Button>
        ) : null}
      </div>
    </div>
  );
}

// ── Strips ────────────────────────────────────────────────────────────────

function Strip({ tone, children, action }: { tone: "warning" | "info" | "error"; children: ReactNode; action?: ReactNode }) {
  const Icon = tone === "error" ? CircleAlert : TriangleAlert;
  return (
    <div
      role={tone === "info" ? "status" : "alert"}
      className={cn(
        "flex flex-wrap items-center gap-x-4 gap-y-2.5 rounded-[14px] border px-4 py-3 text-[13px] leading-relaxed text-foreground",
        tone === "warning" ? "border-warning/40" : tone === "error" ? "border-destructive/40" : "border-hairline",
      )}
    >
      <div className="flex min-w-0 flex-1 basis-[320px] items-start gap-2.5">
        {tone === "info" ? null : <Icon className={cn("mt-[3px] size-4 shrink-0", tone === "error" ? "text-destructive" : "text-warning")} aria-hidden />}
        <div className="min-w-0">{children}</div>
      </div>
      {action}
    </div>
  );
}

function RepairButton({ label }: { label: string }) {
  const t = useT().network.dpi;
  const busy = useDpi((s) => s.busy);
  return (
    <Button size="sm" disabled={busy !== null} title={t.setup.repairHint} onClick={() => void installDpi()}>
      {busy === "install" ? <VantaLoader size={16} tone="mono" /> : <RefreshCw aria-hidden />}
      {busy === "install" ? t.setup.installing : label}
    </Button>
  );
}

function Failure() {
  const t = useT().network.dpi;
  const failure = useDpi((s) => s.failure);
  if (failure === null) return null;
  return (
    <Strip tone="error" action={failure.repair ? <RepairButton label={t.setup.repair} /> : undefined}>
      <p className="font-medium">{failure.title}</p>
      <p className="text-muted-foreground select-text">{failure.message}</p>
    </Strip>
  );
}

function StateStrip({ id, others }: { id: DpiStrip; others: readonly string[] }) {
  const t = useT().network.dpi;
  const setTab = useNetwork((s) => s.setTab);
  switch (id) {
    case "repair":
      return (
        <Strip tone="warning" action={<RepairButton label={t.setup.repair} />}>
          {t.strips.repair}
        </Strip>
      );
    case "doh":
      return (
        <Strip
          tone="warning"
          action={
            <Button size="sm" onClick={() => setTab("dns")}>
              {t.strips.goDns}
            </Button>
          }
        >
          {t.strips.doh}
        </Strip>
      );
    case "conflict":
      return <Strip tone="warning">{t.strips.conflict(others.join(", "))}</Strip>;
    case "held":
      return <Strip tone="info">{t.strips.held}</Strip>;
    case "update":
      return (
        <Strip tone="info" action={<RepairButton label={t.setup.update} />}>
          {t.strips.update}
        </Strip>
      );
  }
}

// ── Settings ──────────────────────────────────────────────────────────────

function SettingsPanel({ settings, activeProfile }: { settings: DpiSettings; activeProfile: DpiProfileId | null }) {
  const t = useT().network.dpi;
  const s = t.settings;
  const busy = useDpi((x) => x.busy !== null);
  const headingId = useId();
  return (
    <Panel>
      <PanelHeader icon={SlidersHorizontal} title={s.title} />
      <div className="flex flex-col gap-5 px-5 pt-2 pb-5">
        <div>
          <h3 id={headingId} className="text-[12px] text-faint">
            {s.profile}
          </h3>
          <div role="radiogroup" aria-labelledby={headingId} className="mt-2 grid gap-2.5 @lg:grid-cols-2 @4xl:grid-cols-4">
            {DPI_PROFILES.map((id) => (
              <label
                key={id}
                className={cn(
                  "flex min-w-0 flex-col rounded-[12px] border px-3.5 py-3 transition-colors duration-150 has-focus-visible:ring-2 has-focus-visible:ring-ring",
                  busy ? "cursor-not-allowed" : "cursor-pointer",
                  settings.profile === id ? "border-brand" : "border-hairline hover:border-hairline-strong",
                )}
              >
                <input type="radio" name="dpi-profile" className="sr-only" checked={settings.profile === id} disabled={busy} onChange={() => void changeSettings({ profile: id })} />
                <span className="flex min-h-5 items-center gap-2 text-[13px] font-medium text-foreground">
                  {t.profiles[id].name}
                  {activeProfile === id && settings.profile !== id ? <span className="text-[11px] font-medium text-faint">{s.inForce}</span> : null}
                </span>
                <span className="mt-1 text-[12px] leading-relaxed text-muted-foreground">{t.profiles[id].text}</span>
              </label>
            ))}
          </div>
        </div>

        <div>
          <h3 className="mb-2 text-[12px] text-faint">{s.scope}</h3>
          <Segmented label={s.scope} options={s.scopes} value={settings.scopeMode} disabled={busy} onChange={(scopeMode) => void changeSettings({ scopeMode })} />
          <p className="mt-2 max-w-[76ch] text-[12px] leading-relaxed text-muted-foreground">{s.scopeHints[settings.scopeMode]}</p>
        </div>

        <div className="grid gap-x-8 gap-y-4 border-t border-hairline pt-4 @3xl:grid-cols-2">
          {(["autoLearn", "discordUdpVoice", "quicDrop", "startOnBoot"] as const).map((key) => (
            <Toggle key={key} title={s.switches[key].title} hint={s.switches[key].hint} checked={settings[key]} disabled={busy} onChange={(on) => void changeSettings({ [key]: on })} />
          ))}
        </div>
      </div>
    </Panel>
  );
}

function Toggle({ title, hint, checked, disabled, onChange }: { title: string; hint: string; checked: boolean; disabled: boolean; onChange: (on: boolean) => void }) {
  const id = useId();
  return (
    <div className="flex items-start gap-4">
      <div className="min-w-0 flex-1">
        <p id={id} className="text-[13px] font-medium text-foreground">
          {title}
        </p>
        <p id={`${id}-hint`} className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">
          {hint}
        </p>
      </div>
      <Switch className="mt-0.5" aria-labelledby={id} aria-describedby={`${id}-hint`} checked={checked} disabled={disabled} onCheckedChange={onChange} />
    </div>
  );
}

// ── Removing, and starting next to another tool ───────────────────────────

function RemovePanel() {
  const m = useT();
  const t = m.network.dpi.remove;
  const busy = useDpi((s) => s.busy);
  const open = useDpi((s) => s.asking === "uninstall");
  const ask = useDpi((s) => s.ask);
  return (
    <Panel className="flex-row flex-wrap items-center gap-x-6 gap-y-3 px-5 py-4">
      <p className="min-w-0 flex-1 basis-[320px] text-[13px] leading-relaxed text-muted-foreground">{t.hint}</p>
      <Button className="text-destructive" disabled={busy !== null} onClick={() => ask("uninstall")}>
        {busy === "uninstall" ? <VantaLoader size={16} tone="mono" /> : <Trash2 aria-hidden />}
        {busy === "uninstall" ? t.running : t.action}
      </Button>
      <Dialog open={open} onOpenChange={(on) => ask(on ? "uninstall" : null)}>
        <DialogContent size="sm" title={t.title} description={t.body}>
          <DialogBody>
            <ul className="flex list-disc flex-col gap-1.5 pl-4 text-[13px] leading-relaxed text-muted-foreground">
              {t.points.map((point) => (
                <li key={point}>{point}</li>
              ))}
            </ul>
          </DialogBody>
          <DialogFooter className="justify-end">
            <DialogClose asChild>
              <Button variant="ghost">{m.common.cancel}</Button>
            </DialogClose>
            <Button className="text-destructive" onClick={() => void uninstallDpi()}>
              <Trash2 aria-hidden />
              {t.action}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Panel>
  );
}

function ConflictDialog({ others }: { others: readonly string[] }) {
  const m = useT();
  const t = m.network.dpi.conflict;
  const open = useDpi((s) => s.asking === "conflict");
  const ask = useDpi((s) => s.ask);
  return (
    <Dialog open={open} onOpenChange={(on) => ask(on ? "conflict" : null)}>
      <DialogContent size="sm" title={t.title} description={t.body}>
        <DialogBody>
          <p className="numeric text-[13px] break-all text-foreground">{others.join(", ")}</p>
          <p className="mt-2 text-[13px] leading-relaxed text-muted-foreground">{t.advice}</p>
        </DialogBody>
        <DialogFooter className="justify-end">
          <DialogClose asChild>
            <Button variant="primary">{m.common.cancel}</Button>
          </DialogClose>
          <Button onClick={() => void startDpi(true)}>{t.startAnyway}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
