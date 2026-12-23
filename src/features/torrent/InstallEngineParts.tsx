import { ChevronDown, CircleAlert, Info, Package } from "lucide-react";
import { type ReactNode, useId, useRef, useState } from "react";
import { formatEta, formatSize } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Input } from "@/components/ui/input";
import { ProgressBar } from "@/components/ui/progress-bar";
import { ScanBeam } from "@/components/ui/scan-beam";
import { Segmented } from "@/components/ui/segmented";
import { Switch } from "@/components/ui/switch";
import { type Messages, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { formatPercent, formatSpeed } from "@/lib/format";
import type { ComponentOption, EngineReport, InstallEngine, InstallPriority, InstallProgress, ProbeReport } from "@/lib/tauri";
import { installBarState, installRatio } from "@/lib/torrent-summary";
import { revealSoon } from "@/lib/reveal";
import { cn } from "@/lib/utils";
import { isLocked, isMissing, type MemoryMode, missingRuntimes } from "./install-options";

type I = Messages["torrent"]["install"];

/** Shown while the probe runs (a short, steady skeleton instead of a flash). */
export function ProbeSkeleton() {
  const e = useT().torrent.install.engine;
  return (
    <div className="relative overflow-hidden rounded-xl border border-card-border px-4 py-3.5" role="status" aria-live="polite">
      <ScanBeam active />
      <p className="flex items-center gap-2 text-[13px] font-medium text-foreground">
        <VantaLoader size={14} /> {e.probing}
      </p>
      <p className="mt-1 text-[12px] text-muted-foreground">{e.probingHint}</p>
      <div className="mt-3 space-y-2" aria-hidden>
        {[62, 48, 55].map((w) => (
          <div key={w} className="h-4 animate-pulse rounded bg-elevated" style={{ width: `${w}%` }} />
        ))}
      </div>
    </div>
  );
}

/** A plain, quiet strip: why the wizard is used. */
export function FallbackStrip({ reason }: { reason: "unsupported" | "failed" | "failedBefore" }) {
  const e = useT().torrent.install.engine;
  return (
    <p className="flex items-start gap-2 rounded-xl border border-card-border bg-elevated px-4 py-3 text-[12px] leading-relaxed text-muted-foreground">
      <Info className="mt-px size-3.5 shrink-0 text-faint" aria-hidden />
      {{ unsupported: e.fallbackUnsupported, failed: e.fallbackFailed, failedBefore: e.fallbackFailedBefore }[reason]}
    </p>
  );
}

function ComponentRow({
  c,
  kind,
  name,
  checked,
  missing,
  onChange,
}: {
  c: ComponentOption;
  kind: "checkbox" | "radio";
  name: string;
  checked: boolean;
  missing: boolean;
  onChange: () => void;
}) {
  const e = useT().torrent.install.engine;
  const locked = isLocked(c);
  const disabled = locked || missing;
  return (
    <li>
      <label className={cn("flex min-w-0 items-start gap-2.5 py-1 text-[13px]", disabled ? "cursor-not-allowed" : "cursor-pointer")}>
        <input
          type={kind}
          name={name}
          checked={checked && !missing}
          disabled={disabled}
          onChange={onChange}
          className="mt-0.5 size-3.5 shrink-0 accent-brand disabled:opacity-60"
        />
        <span className={cn("min-w-0 flex-1 truncate", missing ? "text-faint" : "text-foreground")} title={c.description || c.name}>
          {c.description || c.name}
        </span>
        {locked ? <span className="shrink-0 text-[11px] text-faint">{e.required}</span> : null}
        {missing ? <span className="shrink-0 text-[11px] text-warning">{e.archiveMissing}</span> : null}
      </label>
    </li>
  );
}

/** Base components are locked, `exclusive` ones are one radio group, missing archives are off. */
export function ComponentList({
  report,
  selected,
  onToggle,
}: {
  report: ProbeReport;
  selected: ReadonlySet<string>;
  onToggle: (name: string) => void;
}) {
  const e = useT().torrent.install.engine;
  const group = useId();
  const regular = report.components.filter((c) => !c.exclusive);
  const exclusive = report.components.filter((c) => c.exclusive);
  if (report.components.length === 0) return null;
  return (
    <div className="rounded-xl border border-card-border px-4 py-3.5">
      <p className="text-[13px] font-medium text-foreground">{e.componentsTitle}</p>
      {regular.length > 0 ? (
        <ul className="mt-2" aria-label={e.componentsTitle}>
          {regular.map((c) => (
            <ComponentRow
              key={c.name}
              c={c}
              kind="checkbox"
              name={`${group}-${c.name}`}
              checked={selected.has(c.name)}
              missing={isMissing(c, report.missingArchives)}
              onChange={() => onToggle(c.name)}
            />
          ))}
        </ul>
      ) : null}
      {exclusive.length > 0 ? (
        <fieldset className="mt-2 min-w-0 border-0 p-0">
          <legend className="text-[12px] text-faint">{e.languageGroup}</legend>
          <ul role="radiogroup" aria-label={e.languageGroup}>
            {exclusive.map((c) => (
              <ComponentRow
                key={c.name}
                c={c}
                kind="radio"
                name={`${group}-lang`}
                checked={selected.has(c.name)}
                missing={isMissing(c, report.missingArchives)}
                onChange={() => onToggle(c.name)}
              />
            ))}
          </ul>
        </fieldset>
      ) : null}
      {report.outputBytes !== null ? <p className="tabular-nums mt-2 text-[12px] text-faint"><Rich text={e.outputSize("{size}")} values={{ size: <span className="numeric">{formatSize(report.outputBytes)}</span> }} /></p> : null}
    </div>
  );
}

/** A small, calm note: runtimes the engine will not install. */
export function RuntimeBadge({ report, onMaintenance }: { report: ProbeReport; onMaintenance: () => void }) {
  const e = useT().torrent.install.engine;
  const missing = missingRuntimes(report);
  if (missing.length === 0) return null;
  return (
    <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[12px] leading-relaxed text-muted-foreground">
      <Package className="size-3.5 shrink-0 text-faint" aria-hidden />
      <span>{e.runtimesMissing(missing.map((r) => r.label).join(", "))}</span>
      <button type="button" onClick={onMaintenance} className="text-brand underline-offset-2 hover:underline focus-visible:underline">
        {e.openMaintenance}
      </button>
    </p>
  );
}

/** Keep the computer usable, or finish sooner. One line says what the choice does. */
export function PriorityPicker({ engine, value, onChange }: { engine: InstallEngine; value: InstallPriority; onChange: (mode: InstallPriority) => void }) {
  const e = useT().torrent.install.engine;
  return (
    <div className="space-y-2">
      <p className="text-[12px] text-muted-foreground">{e.priority}</p>
      <Segmented<InstallPriority> label={e.priority} options={e.priorityModes} value={value} onChange={onChange} />
      <p className="text-[12px] leading-relaxed text-faint">{(engine === "arc" ? e.priorityHints : e.priorityHintsWizard)[value]}</p>
    </div>
  );
}

/** Collapsed by default: RAM, and the switch to the classic wizard. */
export function AdvancedDrawer({
  report,
  memoryMode,
  memoryGb,
  onMemoryMode,
  onMemoryGb,
  wizard,
  onWizard,
}: {
  report: ProbeReport;
  memoryMode: MemoryMode;
  memoryGb: number;
  onMemoryMode: (mode: MemoryMode) => void;
  onMemoryGb: (gb: number) => void;
  wizard: boolean;
  onWizard: (wizard: boolean) => void;
}) {
  const e = useT().torrent.install.engine;
  const [open, setOpen] = useState(false);
  const panel = useId();
  const shown = useRef<HTMLDivElement>(null);
  const autoGb = report.memory.autoLimitGb;
  return (
    <div className="rounded-xl border border-card-border">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={panel}
        onClick={() => {
          if (!open) revealSoon(shown);
          setOpen(!open);
        }}
        className="flex w-full items-center gap-2 px-4 py-3 text-left text-[13px] font-medium text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <span className="flex-1">{e.advanced}</span>
        <ChevronDown className={cn("size-4 text-faint transition-transform duration-150", open && "rotate-180")} aria-hidden />
      </button>
      {open ? (
        <div id={panel} ref={shown} className="reveal-in space-y-4 border-t border-hairline px-4 py-3.5">
          <div className="space-y-2">
            <p className="text-[12px] text-muted-foreground">{e.memory}</p>
            <Segmented<MemoryMode>
              label={e.memory}
              options={{ auto: e.memoryAuto, custom: e.memoryCustom }}
              value={memoryMode}
              onChange={onMemoryMode}
            />
            {memoryMode === "auto" && autoGb !== null ? <p className="tabular-nums text-[12px] text-faint"><Rich text={e.memoryAutoHint} values={{ size: <span className="numeric">{autoGb} GB</span> }} /></p> : null}
            {memoryMode === "custom" ? (
              <label className="flex items-center gap-2 text-[12px] text-muted-foreground">
                {e.memoryLimit}
                <Input
                  type="number"
                  inputMode="numeric"
                  min={1}
                  max={256}
                  value={memoryGb}
                  onChange={(ev) => onMemoryGb(Number(ev.target.value))}
                  className="numeric h-8 w-20"
                />
              </label>
            ) : null}
          </div>
          <label className="flex items-start gap-3 text-[12px]">
            <Switch checked={wizard} onCheckedChange={onWizard} aria-label={e.useWizard} className="mt-0.5" />
            <span className="min-w-0">
              <span className="block text-[13px] text-foreground">{e.useWizard}</span>
              <span className="mt-0.5 block text-muted-foreground">{e.useWizardHint}</span>
            </span>
          </label>
        </div>
      ) : null}
    </div>
  );
}

// ── While the engine runs ─────────────────────────────────────────────────────────

export function durationText(i: I, secs: number): string {
  const s = Math.max(0, Math.round(secs));
  const m = Math.floor(s / 60);
  return m > 0 ? i.elapsedMinutes(m, s % 60) : i.elapsedSeconds(s);
}

function Stat({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <p className="text-[12px] text-faint">{label}</p>
      <p className="numeric -mb-1 mt-1 truncate pb-1 text-[15px] leading-none font-medium text-foreground">{children}</p>
    </div>
  );
}

/** Big percentage and bar of the whole install, stage/step, live speed and time left. */
export function EngineProgress({ install }: { install: InstallProgress }) {
  const t = useT();
  const e = t.torrent.install.engine;
  const ratio = installRatio(install);
  const stopping = install.cancelRequested;
  const stage = install.stage ? e.stages[install.stage] : e.stages.preparing;
  return (
    <div className="relative overflow-hidden rounded-xl border border-card-border px-5 py-4">
      <ScanBeam active={!stopping} />
      <div className="flex items-end justify-between gap-4">
        <p className="numeric text-[28px] leading-none font-medium text-foreground">{ratio === null ? "—" : formatPercent(ratio)}</p>
        <div className="min-w-0 text-right">
          <p className="text-[13px] font-medium text-foreground">{stopping ? e.stopping : stage}</p>
          {install.step ? (
            <p className="tabular-nums mt-0.5 flex min-w-0 justify-end gap-2 text-[12px] text-muted-foreground">
              <span className="shrink-0">{e.stepOf(install.step.index, install.step.total)}</span>
              {install.step.file ? (
                <span className="numeric min-w-0 truncate text-faint" title={install.step.file}>
                  {install.step.file}
                </span>
              ) : null}
            </p>
          ) : null}
        </div>
      </div>
      <ProgressBar className="mt-3" label={e.progressLabel} value={ratio} state={installBarState(install)} work="install" />
      <div className="mt-4 grid grid-cols-3 gap-4">
        <Stat label={e.unpacked}>{formatSize(install.writtenBytes)}</Stat>
        <Stat label={e.speed}>{install.bytesPerSec === null || stopping ? "—" : formatSpeed(install.bytesPerSec)}</Stat>
        <Stat label={e.eta}>{stopping ? "—" : install.etaSecs === null ? <span className="font-sans">{e.etaUnknown}</span> : formatEta(install.etaSecs)}</Stat>
      </div>
      <p className="numeric mt-4 truncate text-[12px] text-faint select-text" title={install.target}>
        {install.target}
      </p>
      {stopping ? (
        <p className="mt-3 flex items-start gap-1.5 text-[12px] leading-relaxed text-muted-foreground">
          <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
          {e.stoppingHint}
        </p>
      ) : null}
    </div>
  );
}

// ── After: the engine's report ────────────────────────────────────────────────────────

/** Foldable technical log: what stopped the run, then the last (at most 30) warnings and errors. */
export function EngineLog({ report }: { report: EngineReport }) {
  const e = useT().torrent.install.engine;
  const [open, setOpen] = useState(false);
  const panel = useId();
  const shown = useRef<HTMLUListElement>(null);
  const lines = [...report.problems.map((text) => ({ level: "error" as const, text })), ...report.messages];
  if (report.error) lines.unshift({ level: "error", text: report.error });
  if (lines.length === 0) return null;
  return (
    <div className="mt-3">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={panel}
        onClick={() => {
          if (!open) revealSoon(shown);
          setOpen(!open);
        }}
        className="flex items-center gap-1.5 text-[12px] text-muted-foreground outline-none hover:text-foreground focus-visible:text-foreground"
      >
        <ChevronDown className={cn("size-3.5 transition-transform duration-150", open && "rotate-180")} aria-hidden />
        {e.logLabel}
        <span className="tabular-nums text-faint">· {e.logLines(lines.length)}</span>
      </button>
      {open ? (
        <ul id={panel} ref={shown} aria-label={e.logLabel} className="reveal-in numeric mt-2 max-h-40 space-y-1 overflow-y-auto rounded-lg border border-hairline bg-canvas p-2.5 text-[11px] select-text">
          {lines.map((m, idx) => (
            // The log may repeat a line; its order is the identity.
            // biome-ignore lint/suspicious/noArrayIndexKey: ordered, append-only list
            <li key={idx} className={cn("break-words", m.level === "error" ? "text-destructive" : "text-warning")}>
              <span className="mr-1.5 font-sans uppercase">{m.level === "error" ? e.logError : e.logWarn}</span>
              {m.text}
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
