import { CheckCircle2, ChevronDown, CircleAlert, CircleX, Download, Eraser, FolderOpen, Info, Power, ScanSearch, TriangleAlert } from "lucide-react";
import { useEffect, useState } from "react";
import { formatAgo } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { BusyButton } from "@/components/ui/busy-button";
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { Figure } from "@/components/ui/figure";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { ScanBeam } from "@/components/ui/scan-beam";
import { StatusDot, type StatusTone } from "@/components/ui/status-dot";
import { type CacheId, type CacheTarget, type CleanReport, errorMessage, ipc, type RuntimeState, type RuntimeStatus } from "@/lib/tauri";
import { useSteady } from "@/lib/use-steady";
import { cn } from "@/lib/utils";
import { formatCount, lower, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import {
  type CacheCategory,
  categoryLabel,
  cleanableBytes,
  cleanableByCategory,
  defaultSelection,
  groupCaches,
  isCleanable,
  isShaderCache,
  missingRuntimes,
  type ReadinessTone,
  readinessLines,
  runtimeReadiness,
  runtimesOpenByDefault,
} from "./care";
import { useHub } from "./hub-store";
import { SetupFilesPanel } from "./SetupFilesPanel";
import { loadMaintenanceStats, rescanCaches, type ScanStep, scanSystem, useSystem } from "./system-store";

const STATE_LOOK: Record<RuntimeState, { icon: typeof CheckCircle2; tone: string }> = {
  installed: { icon: CheckCircle2, tone: "text-foreground" },
  partial: { icon: CircleAlert, tone: "text-warning" },
  missing: { icon: CircleX, tone: "text-destructive" },
};

const CATEGORY_SWATCH: Record<CacheCategory, string> = { shader: "bg-brand", temp: "bg-brand-alt", apps: "bg-muted-foreground", backups: "bg-faint/45" };

export function CareTab() {
  const t = useT();
  const c = t.maintenance.care;
  const care = useSystem((s) => s.care);
  const scanning = useSystem((s) => s.scanning);
  const scanRequest = useHub((s) => s.scanRequest);

  // Opening the tab scans on its own when there is no scan in memory; the
  // palette's "Sistemi tara" (also when it opened this tab) scans again, once per request.
  useEffect(() => {
    const { care: current, scanning: running } = useSystem.getState();
    if (useHub.getState().takeScanRequest()) void scanSystem();
    else if (current === null && !running) void scanSystem();
  }, [scanRequest]);

  useEffect(() => loadMaintenanceStats(), []);

  if (care === null) {
    return scanning ? (
      <FirstScan />
    ) : (
      <EmptyState
        icon={ScanSearch}
        title={c.scanFailedTitle}
        description={c.scanFailedBody}
      >
        <Button className="mt-5" variant="primary" onClick={() => void scanSystem()}>
          <ScanSearch aria-hidden />
          {t.common.retry}
        </Button>
      </EmptyState>
    );
  }

  const missing = missingRuntimes(care.runtimes);
  return (
    <div className="flex flex-col gap-3">
      <HealthHero runtimes={care.runtimes} caches={care.caches} />

      {/* Only when something is missing: every runtime with its official download. */}
      {runtimesOpenByDefault(care.runtimes) ? (
        <Panel className="border-warning/35">
          <PanelHeader title={c.runtimesMissing(missing.length)} />
          <ul className="grid grid-cols-1 gap-2 px-5 pt-2 pb-5 @2xl:grid-cols-2">
            {care.runtimes.map((r) => (
              <RuntimeRow key={r.id} runtime={r} />
            ))}
          </ul>
        </Panel>
      ) : null}

      {/* One above the other: beside the tall cache panel a short startup list left a hole; its rows flow in columns instead. */}
      <CachePanel caches={care.caches} />
      <StartupPanel />

      <SetupFilesPanel />
    </div>
  );
}

// ── First scan: the three parts and where each is ─────────────────────────

const SCAN_STEPS: readonly ScanStep[] = ["runtimes", "caches", "readiness"];

function FirstScan() {
  const c = useT().maintenance.care;
  const steps = useSystem((s) => s.scanSteps);
  return (
    <Panel aria-live="polite">
      <ScanBeam active />
      <div className="flex items-start gap-4 px-6 py-6">
        <VantaLoader size={24} className="shrink-0" />
        <div className="min-w-0 flex-1">
          <p className="text-[15px] font-medium text-foreground">{c.scanningTitle}</p>
          <p className="mt-0.5 text-[13px] text-muted-foreground">{c.readOnlyNote}</p>
          <ul className="mt-4 flex flex-col gap-2 text-[13px]">
            {SCAN_STEPS.map((step) => {
              const done = steps?.[step] === "done";
              return (
                <li key={step} className="flex items-center gap-2.5">
                  {done ? <CheckCircle2 className="size-4 shrink-0 text-foreground" aria-hidden /> : <VantaLoader size={16} className="shrink-0" />}
                  <span className={done ? "text-muted-foreground" : "text-foreground"}>{c.steps[step]}</span>
                  <span className="ml-auto text-[12px] text-faint">{done ? c.stepDone : c.stepRunning}</span>
                </li>
              );
            })}
          </ul>
        </div>
      </div>
    </Panel>
  );
}

// ── Health: one panel ─────────────────────────────────────────────────────

/** The one number that can be acted on is large; the rest are lines beside it, what Windows is set to is below. */
function HealthHero({ runtimes, caches }: { runtimes: RuntimeStatus[]; caches: CacheTarget[] }) {
  const c = useT().maintenance.care;
  const stats = useSystem((s) => s.stats);
  const [versionsOpen, setVersionsOpen] = useState(false);
  const { ready, total, missing } = runtimeReadiness(runtimes);
  const cleanable = cleanableBytes(caches);
  const categories = cleanableByCategory(caches);

  return (
    <Panel aria-label={c.health}>
      <div className="grid grid-cols-1 gap-x-8 gap-y-6 p-5 @4xl:grid-cols-[minmax(0,7fr)_minmax(0,5fr)]">
        <div className="min-w-0">
          <h2 className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">{c.cleanable}</h2>
          <p className="numeric mt-3 text-[28px] leading-none font-semibold tracking-[-0.02em] text-foreground"><Figure unit={11}>{formatBytes(cleanable)}</Figure></p>
          <div
            role="img"
            aria-label={c.breakdown(categories.map((x) => `${categoryLabel(x.category)} ${formatBytes(x.bytes)}`).join(", ") || c.none)}
            className="mt-4 flex h-2 w-full overflow-hidden rounded-full bg-track"
          >
            {categories.map((x) => (
              <span key={x.category} className={cn("h-full border-r border-surface last:border-r-0", CATEGORY_SWATCH[x.category])} style={{ width: `${(x.bytes / cleanable) * 100}%` }} />
            ))}
          </div>
          {categories.length > 0 ? (
            <ul className="mt-3 flex flex-wrap gap-x-5 gap-y-1 text-[12px] text-muted-foreground">
              {categories.map((x) => (
                <li key={x.category} className="flex items-center gap-1.5">
                  <span aria-hidden className={cn("size-2 rounded-[3px]", CATEGORY_SWATCH[x.category])} />
                  {categoryLabel(x.category)}
                  <span className="numeric text-foreground"><Figure>{formatBytes(x.bytes)}</Figure></span>
                </li>
              ))}
            </ul>
          ) : (
            <p className="mt-3 text-[12px] text-muted-foreground">{c.nothingToClean}</p>
          )}
        </div>

        <dl className="flex min-w-0 flex-col justify-center gap-4 border-hairline @4xl:border-l @4xl:pl-8">
          <div className="min-w-0">
            <dt className="text-[12px] text-faint">{c.runtimes}</dt>
            <dd className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-[13px] text-foreground">
              <span>
                <span className="tabular-nums">
                  {ready}/{total}
                </span>{" "}
                {lower(c.ready)}
              </span>
              {missing > 0 ? (
                <Badge tone="warning" size="sm" className="tabular-nums">
                  <TriangleAlert aria-hidden />
                  {c.missingCount(missing)}
                </Badge>
              ) : (
                <button
                  type="button"
                  aria-expanded={versionsOpen}
                  onClick={() => setVersionsOpen((v) => !v)}
                  className="flex items-center gap-1 rounded text-[12px] text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
                >
                  {versionsOpen ? c.hideVersions : c.showVersions}
                  <ChevronDown className={cn("size-3.5 transition-transform", versionsOpen && "rotate-180")} aria-hidden />
                </button>
              )}
            </dd>
          </div>
          <div className="min-w-0">
            <dt className="text-[12px] text-faint">{c.totalFreed}</dt>
            <dd className="mt-1 text-[13px] text-muted-foreground">
              <span className="numeric text-foreground"><Figure>{stats ? formatBytes(stats.totalFreedBytes) : "…"}</Figure></span>
              <span className="mx-2 text-faint">·</span>
              {stats && stats.cleanRuns > 0 ? (
                <Rich
                  text={c.freedRuns}
                  values={{
                    runs: <span className="tabular-nums">{stats.cleanRuns}</span>,
                    ago: <span className="tabular-nums whitespace-nowrap">{formatAgo(stats.lastCleanedAt)}</span>,
                  }}
                />
              ) : (
                c.freedEmpty
              )}
            </dd>
          </div>
        </dl>
      </div>

      {versionsOpen && missing === 0 ? (
        <ul className="grid grid-cols-1 gap-x-8 gap-y-1.5 border-t border-hairline px-5 py-3 text-[12px] @3xl:grid-cols-2">
          {runtimes.map((r) => (
            <li key={r.id} className="flex flex-wrap items-baseline gap-x-3 leading-relaxed">
              <span className="min-w-0 flex-[1_1_120px] break-words text-foreground">{r.name}</span>
              <span className={cn("min-w-0 flex-[1_1_170px] break-words text-muted-foreground", r.state === "installed" ? "numeric" : "tabular-nums")}>{r.detail}</span>
            </li>
          ))}
        </ul>
      ) : null}

      <ReadinessStrip />
    </Panel>
  );
}

// ── Runtimes ──────────────────────────────────────────────────────────────

function RuntimeRow({ runtime }: { runtime: RuntimeStatus }) {
  const m = useT().maintenance;
  const state = STATE_LOOK[runtime.state];
  const Icon = state.icon;
  const openDownload = () =>
    ipc.maintenance
      .openRuntimeDownload(runtime.id)
      .catch((e: unknown) => notify({ tone: "error", title: m.notices.downloadPageFailed, message: errorMessage(e) }));
  return (
    <li className="flex items-start gap-3 rounded-xl border border-card-border px-4 py-3">
      <Icon className={cn("mt-0.5 size-4 shrink-0", state.tone)} aria-hidden />
      <div className="min-w-0 flex-1">
        <p className="flex flex-wrap items-baseline gap-x-2 text-[13px]">
          <span className="font-medium text-foreground">{runtime.name}</span>
          <span className={cn("text-[12px]", state.tone)}>{m.care.states[runtime.state]}</span>
        </p>
        {/* Installed, it is the version; else a sentence. */}
        <p className={cn("mt-0.5 text-[12px] break-words text-muted-foreground", runtime.state === "installed" ? "numeric" : "tabular-nums")}>{runtime.detail}</p>
      </div>
      {runtime.state !== "installed" ? (
        <Button size="sm" variant="secondary" onClick={() => void openDownload()} title={m.care.downloadTitle}>
          <Download aria-hidden />
          {m.care.download}
        </Button>
      ) : null}
    </li>
  );
}

// ── System & game readiness (read-only) ──────────────────────────────────

const DOT_TONE: Record<ReadinessTone, StatusTone> = { good: "ok", attention: "warn", unknown: "idle" };

/** One line: Game Mode · HAGS · Güç planı, each with its state. Read-only. */
function ReadinessStrip() {
  const c = useT().maintenance.care;
  const readiness = useSystem((s) => s.readiness);
  const step = useSystem((s) => s.scanSteps?.readiness);
  return (
    <section aria-label={c.readinessLabel} className="flex flex-wrap items-center gap-x-5 gap-y-2 border-t border-hairline px-5 py-3">
      <span className="shrink-0 text-[12px] text-faint" title={c.readinessTitle}>
        {c.gameReadiness}
      </span>
      {readiness === null ? (
        <span className="flex items-center gap-2 text-[13px] text-muted-foreground">
          {step === "running" ? <VantaLoader size={14} /> : null}
          {step === "running" ? c.reading : c.unreadable}
        </span>
      ) : (
        <ul className="flex min-w-0 flex-1 flex-wrap items-center gap-x-5 gap-y-1.5">
          {readinessLines(readiness).map((line, i) => (
            <li key={line.short} className={cn("flex min-w-0 items-center gap-2 text-[13px]", i > 0 && "@3xl:border-l @3xl:border-card-border @3xl:pl-5")} title={`${line.label} — ${line.hint}`}>
              <StatusDot tone={DOT_TONE[line.tone]} />
              <span className="text-muted-foreground">{line.short}</span>
              <span className={cn("tabular-nums truncate font-medium", line.tone === "attention" ? "text-warning" : "text-foreground")}>{line.value}</span>
            </li>
          ))}
        </ul>
      )}
      <span className="ml-auto hidden shrink-0 text-[12px] text-faint @4xl:inline">{c.readOnly}</span>
    </section>
  );
}

/**
 * The user's `Run` key: what starts with Windows (read-only). The header, the
 * rows in up to three columns (scrolling past a few rows), and the note in its
 * own fixed band below, so rows never run under it.
 */
function StartupPanel({ className }: { className?: string }) {
  const c = useT().maintenance.care;
  const readiness = useSystem((s) => s.readiness);
  const items = readiness?.startup ?? [];
  return (
    <Panel className={cn("flex flex-col overflow-hidden", className)}>
      <PanelHeader
        className="shrink-0"
        title={c.startup}
        aside={<span className="tabular-nums text-[12px] text-muted-foreground">{readiness === null ? "…" : items.length === 0 ? c.startupNone : c.startupCount(items.length)}</span>}
      />
      {items.length > 0 ? (
        <ul className="mt-1 grid max-h-[320px] min-h-0 flex-1 grid-cols-1 content-start gap-x-6 overflow-y-auto px-2 pb-2 @3xl:grid-cols-2 @6xl:grid-cols-3">
          {items.map((item) => (
            <li key={item.name} className="flex min-w-0 items-baseline gap-3 border-t border-hairline px-3 py-2 text-[12px]">
              <span className="min-w-0 flex-1 truncate text-foreground" title={item.name}>
                {item.name}
              </span>
              <span className="numeric max-w-[45%] shrink-0 truncate text-muted-foreground" title={item.program}>
                {programName(item.program)}
              </span>
            </li>
          ))}
        </ul>
      ) : (
        <p className="min-h-0 flex-1 px-5 pt-1 pb-4 text-[13px] text-muted-foreground">{readiness === null ? c.reading : c.startupEmpty}</p>
      )}
      <p className="flex shrink-0 items-start gap-1.5 border-t border-hairline px-5 py-3 text-[12px] leading-relaxed text-faint">
        <Power className="mt-0.5 size-3.5 shrink-0" aria-hidden />
        {c.startupNote}
      </p>
    </Panel>
  );
}

/** `"C:\…\chrome.exe" --flag` → `chrome.exe` (the full command stays in the tooltip). */
function programName(command: string): string {
  const text = command.trim().replace(/^"/, "");
  if (text === "") return "—";
  // Up to the executable's extension (paths may contain spaces), else the first word.
  const exe = /^(.*?\.(?:exe|bat|cmd|lnk))(?:"|\s|$)/i.exec(text)?.[1] ?? text.split(/[\s"]/)[0] ?? text;
  return exe.split(/[\\/]/).pop() || text;
}

// ── Caches ────────────────────────────────────────────────────────────────

function CachePanel({ caches, className }: { caches: CacheTarget[]; className?: string }) {
  const t = useT();
  const m = t.maintenance;
  const c = m.care;
  const [selected, setSelected] = useState<Set<CacheId>>(() => defaultSelection(caches));
  const [showAbsent, setShowAbsent] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [report, setReport] = useState<CleanReport | null>(null);
  const scanning = useSystem((s) => s.scanning);
  // A quick rescan (after cleaning, after a toggle) shows nothing; only one that lasts does.
  const measuring = useSteady(scanning);

  const present = caches.filter((x) => x.path !== null);
  const absent = caches.filter((x) => x.path === null);
  const groups = groupCaches(present);
  const largest = Math.max(1, ...present.map((x) => x.bytes));
  const chosen = caches.filter((x) => isCleanable(x) && selected.has(x.id));
  const chosenBytes = chosen.reduce((sum, x) => sum + x.bytes, 0);
  const toggle = (id: CacheId, on: boolean) => {
    // A new selection is about the next run: the footer says its size again, not what the last one freed.
    setReport(null);
    setSelected((s) => {
      const next = new Set(s);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  };

  const clean = () => {
    setCleaning(true);
    ipc.maintenance
      .cleanCaches(chosen.map((x) => x.id))
      .then((r) => {
        setReport(r);
        setConfirming(false);
        notify({ tone: "success", title: m.notices.cleaned(formatBytes(r.total.freedBytes)), message: m.notices.filesRemoved(r.total.removedFiles) });
        void rescanCaches();
        loadMaintenanceStats();
      })
      .catch((e: unknown) => notify({ tone: "error", title: m.notices.cleanFailed, message: errorMessage(e) }))
      .finally(() => setCleaning(false));
  };

  const rows = (list: CacheTarget[]) =>
    list.map((x) => (
      <CacheRow key={x.id} cache={x} largest={largest} scanning={measuring} checked={selected.has(x.id)} onToggle={(on) => toggle(x.id, on)} />
    ));

  return (
    <Panel className={className}>
      <ScanBeam active={measuring} />
      <PanelHeader
        title={c.cacheTitle}
        aside={
          measuring ? (
            <span className="flex items-center gap-2 text-[12px] text-muted-foreground" aria-live="polite">
              <VantaLoader size={14} />
              {m.measuring}
            </span>
          ) : null
        }
      />
      <p className="max-w-[72ch] px-5 text-[12px] leading-relaxed text-muted-foreground">
        {c.cacheIntro}
      </p>

      {/* The band sticks inside this box: it never climbs over the title while only the panel's top is in view. */}
      <div>
        {groups.safe.length > 0 ? (
          <section aria-label={c.safeGroup} className="mt-3">
            <GroupHeading title={c.safeGroup} note={c.safeNote} bytes={sumBytes(groups.safe)} />
            <ul className="flex flex-col px-2">{rows(groups.safe)}</ul>
          </section>
        ) : null}
        {groups.shader.length > 0 ? (
          <section aria-label={c.shaderGroup} className="mt-3 border-t border-hairline pt-3">
            <GroupHeading title={c.shaderGroup} note={c.shaderNote} warn={c.shaderWarn} bytes={sumBytes(groups.shader)} />
            <ul className="flex flex-col px-2">{rows(groups.shader)}</ul>
          </section>
        ) : null}

        {absent.length > 0 ? (
          <div className="px-3 pt-1">
            <button
              type="button"
              aria-expanded={showAbsent}
              onClick={() => setShowAbsent((v) => !v)}
              className="flex w-full scroll-mb-24 items-center gap-2 rounded-lg px-2 py-2 text-left text-[12px] text-faint outline-none hover:bg-elevated/50 hover:text-muted-foreground focus-visible:ring-2 focus-visible:ring-ring"
            >
              <ChevronDown className={cn("size-3.5 transition-transform", showAbsent && "rotate-180")} aria-hidden />
              {showAbsent ? c.hideAbsent : c.showAbsent(absent.length)}
              <span className="ml-auto">{c.notOnPc}</span>
            </button>
            {showAbsent ? (
              <ul className="pb-1">
                {absent.map((x) => (
                  <CacheRow key={x.id} cache={x} largest={largest} scanning={false} checked={false} onToggle={() => {}} />
                ))}
              </ul>
            ) : null}
          </div>
        ) : null}

        {/* Stays at the window's lower edge while the rows go by: what is ticked and the button that cleans it are always in view. */}
        <footer className="sticky bottom-0 z-10 mt-2 flex flex-wrap items-center gap-3 rounded-b-[9px] border-t border-hairline bg-surface px-5 py-3.5">
          {report ? (
            <p className="flex items-center gap-2 text-[13px] text-muted-foreground" aria-live="polite">
              <CheckCircle2 className="size-4 shrink-0 text-foreground" aria-hidden />
              <span>
                <Rich text={c.lastClean} values={{ freed: <span className="numeric text-foreground"><Figure>{formatBytes(report.total.freedBytes)}</Figure></span> }} />
                {report.total.skippedFiles > 0 ? (
                  <Rich text={c.skippedInUse} values={{ count: <span className="tabular-nums">{formatCount(report.total.skippedFiles)}</span> }} />
                ) : null}
              </span>
            </p>
          ) : (
            <p className="text-[13px] text-muted-foreground">
              <Rich text={c.selected} values={{ size: <span className="numeric text-foreground"><Figure>{formatBytes(chosenBytes)}</Figure></span> }} />
            </p>
          )}
          <Button
            className="ml-auto"
            variant="primary"
            disabled={scanning || chosen.length === 0}
            title={scanning ? c.cleanAfterScan : undefined}
            onClick={() => setConfirming(true)}
          >
            <Eraser aria-hidden />
            {c.cleanSelected}
          </Button>
        </footer>
      </div>

      <Dialog open={confirming} onOpenChange={(open) => !cleaning && setConfirming(open)}>
        <DialogContent size="sm" title={c.confirmTitle} description={c.confirmBody}>
          <DialogBody>
            <ul className="flex flex-col gap-1.5 text-[13px]">
              {chosen.map((x) => (
                <li key={x.id} className="flex items-baseline gap-3">
                  <span className="min-w-0 flex-1 truncate text-foreground">{c.caches[x.id].label}</span>
                  <span className="numeric text-muted-foreground"><Figure>{formatBytes(x.bytes)}</Figure></span>
                </li>
              ))}
            </ul>
            {chosen.some((x) => x.id === "restoreBackups") ? (
              <p className="mt-3 flex items-start gap-2 text-[12px] leading-relaxed text-muted-foreground">
                <Info className="mt-0.5 size-3.5 shrink-0" aria-hidden />
                {c.backupsSelected}
              </p>
            ) : null}
            {chosen.some(isShaderCache) ? (
              <p className="mt-3 flex items-start gap-2 text-[12px] leading-relaxed text-muted-foreground">
                <Info className="mt-0.5 size-3.5 shrink-0" aria-hidden />
                {c.shaderSelected}
              </p>
            ) : null}
            {chosen.some((x) => x.id === "discordCache" || x.id === "steamHtml" || x.id === "epicWeb") ? (
              <p className="mt-3 flex items-start gap-2 text-[12px] leading-relaxed text-muted-foreground">
                <Info className="mt-0.5 size-3.5 shrink-0" aria-hidden />
                {c.launchersOpen}
              </p>
            ) : null}
            <p className="mt-3 border-t border-hairline pt-3 text-[13px] text-muted-foreground">
              <Rich text={c.total} values={{ size: <span className="numeric text-foreground"><Figure>{formatBytes(chosenBytes)}</Figure></span> }} />
            </p>
          </DialogBody>
          <DialogFooter className="justify-end">
            <DialogClose asChild>
              <Button variant="ghost" disabled={cleaning}>
                {t.common.cancel}
              </Button>
            </DialogClose>
            <BusyButton busy={cleaning} icon={<Eraser aria-hidden />} variant="primary" disabled={cleaning || scanning} onClick={clean}>
              {c.clean}
            </BusyButton>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Panel>
  );
}

function sumBytes(list: CacheTarget[]): number {
  return list.reduce((sum, c) => sum + c.bytes, 0);
}

function GroupHeading({ title, note, warn, bytes }: { title: string; note: string; warn?: string; bytes: number }) {
  return (
    <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 px-5 pb-1.5">
      <h3 className="text-[12px] font-medium tracking-[0.01em] text-foreground">{title}</h3>
      <span className="text-[12px] text-faint">{note}</span>
      {warn ? (
        <Badge tone="warning" size="sm">
          <Info aria-hidden />
          {warn}
        </Badge>
      ) : null}
      <span className="numeric ml-auto text-[12px] text-muted-foreground"><Figure>{bytes > 0 ? formatBytes(bytes) : "—"}</Figure></span>
    </div>
  );
}

/**
 * One cache: checkbox, name and description, then on the right the size and
 * a fixed-width (92 px) mini bar of its share of the biggest cache, so the
 * bars line up row to row. While a scan runs the size cell shows the loader.
 * The path is not in the row: it is the tooltip of the open-folder button.
 */
function CacheRow({
  cache: c,
  largest,
  scanning,
  checked,
  onToggle,
}: {
  cache: CacheTarget;
  largest: number;
  scanning: boolean;
  checked: boolean;
  onToggle: (on: boolean) => void;
}) {
  const m = useT().maintenance;
  const text = m.care.caches[c.id];
  const available = isCleanable(c);
  const openFolder = () => {
    if (c.path) ipc.storage.openFolder(c.path).catch((e: unknown) => notify({ tone: "error", title: m.notices.folderOpenFailed, message: errorMessage(e) }));
  };
  return (
    // Room under what the keyboard reaches: the band with the button lies over the lower edge.
    <li className="flex items-center gap-1 rounded-lg hover:bg-elevated/40 [&_:is(input,button)]:scroll-mb-24">
      <label className={cn("flex min-w-0 flex-1 items-start gap-3 px-3 py-2.5", available ? "cursor-pointer" : "cursor-default opacity-55")}>
        <input
          type="checkbox"
          className="mt-0.5 size-4 shrink-0 accent-brand-control"
          disabled={!available}
          checked={available && checked}
          onChange={(e) => onToggle(e.target.checked)}
        />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[13px] text-foreground">{text.label}</span>
          <span className="block text-[12px] leading-relaxed text-muted-foreground">{text.description}</span>
        </span>
      </label>
      <div className="flex shrink-0 items-center gap-2.5 pr-1">
        <span className="numeric flex w-[68px] justify-end text-right text-[13px] text-foreground">
          {scanning ? (
            <VantaLoader size={14} label={m.care.measuringShort} />
          ) : c.path === null ? (
            <span className="font-sans text-faint">{m.care.absent}</span>
          ) : c.bytes > 0 ? (
            <Figure>{formatBytes(c.bytes)}</Figure>
          ) : (
            <span className="font-sans text-faint">{m.care.empty}</span>
          )}
        </span>
        <span aria-hidden className={cn("h-1 w-[92px] shrink-0 overflow-hidden rounded-full bg-track transition-opacity", scanning && "opacity-40")}>
          <span className="block h-full origin-left rounded-full bg-brand/80 transition-transform duration-300" style={{ transform: `scaleX(${available ? c.bytes / largest : 0})` }} />
        </span>
        {c.path ? (
          <Button size="icon" variant="ghost" className="size-7" aria-label={m.care.openFolder(text.label)} title={c.path} onClick={openFolder}>
            <FolderOpen aria-hidden />
          </Button>
        ) : (
          <span className="size-7 shrink-0" />
        )}
      </div>
    </li>
  );
}
