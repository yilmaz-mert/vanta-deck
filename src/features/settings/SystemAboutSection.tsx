import { type ReactNode, useEffect, useState } from "react";
import { ChevronDown, FolderOpen } from "lucide-react";
import { describeGlobalShortcut, openDataDir, PALETTE_GLOBAL_KEYS, useCoreStatus } from "@/app/core-status";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { CopyButton } from "@/components/ui/copy-button";
import { KeyCombo } from "@/components/ui/kbd";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { PathActions } from "@/components/ui/path-actions";
import { StatusDot } from "@/components/ui/status-dot";
import { dateFormat, type Messages, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { formatBytes } from "@/lib/format";
import { cn } from "@/lib/utils";
import { DIAGNOSTICS_LINES, diagnosticsText, maskParts } from "./diagnostics";
import { current, isStep, progress, ROADMAP, type Stage, type Step, stageState } from "./roadmap";
import { type DiagnosticsReport, errorMessage, ipc } from "@/lib/tauri";

/** "Komut ve tepsi" and "Çekirdek ve yol haritası": developer/diagnostic cards that used to sit on the overview. */

// ── Command & tray controls ───────────────────────────────────────────────

export function ControlsSection() {
  const setPaletteOpen = useUiStore((s) => s.setPaletteOpen);
  const snapshot = useCoreStatus((s) => s.snapshot);
  const t = useT().settings.controls;
  const shortcut = describeGlobalShortcut(snapshot);

  return (
    <Panel data-setting="controls">
      <PanelHeader title={t.title} />
      <ul className="flex flex-col px-5 pb-2">
        <ControlRow
          title={t.palette}
          description={t.paletteHint}
          control={
            <Button size="sm" onClick={() => setPaletteOpen(true)}>
              {t.open}
              <KeyCombo keys={["Ctrl", "K"]} />
            </Button>
          }
        />
        <ControlRow
          title={t.widget}
          description={t.widgetHint}
          control={
            <Button
              size="sm"
              onClick={() => {
                ipc.toggleTrayWidget().catch((err: unknown) => console.error("toggle widget failed", err));
              }}
            >
              {t.show}
            </Button>
          }
        />
        <ControlRow
          title={t.globalShortcut}
          description={shortcut.description}
          control={
            <span className="flex flex-col items-end gap-1.5">
              <KeyCombo keys={PALETTE_GLOBAL_KEYS} />
              <span className="flex items-center gap-1.5 text-[12px] text-muted-foreground">
                <StatusDot tone={shortcut.tone} />
                {shortcut.label}
              </span>
            </span>
          }
        />
      </ul>
    </Panel>
  );
}

function ControlRow({ title, description, control }: { title: string; description: string; control: ReactNode }) {
  return (
    <li className="flex items-center gap-4 border-b border-hairline py-3.5 last:border-b-0">
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium text-foreground">{title}</p>
        <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">{description}</p>
      </div>
      {control}
    </li>
  );
}

// ── Diagnostics (Step 16 F5) ─────────────────────────────────────────────

/** The folder's size limit, as `core::logging::FOLDER_CAP` keeps it. */
const LOG_FOLDER_CAP = "20 MB";

/** A fresh report and the text it makes; the services are asked through their own cards' commands. */
async function collectDiagnostics(): Promise<{ report: DiagnosticsReport; text: string }> {
  const [report, hardware, dpi] = await Promise.all([
    ipc.diagnostics.report(DIAGNOSTICS_LINES),
    ipc.hardware.state().catch(() => null),
    ipc.network.serviceStatus().then(
      (s) => s.dpi,
      () => null,
    ),
  ]);
  return { report, text: diagnosticsText(report, hardware, dpi) };
}

/** "Tanı": what the copy holds, seen before it leaves, and where the log lies. */
export function DiagnosticsSection() {
  const t = useT().settings;
  const d = t.diagnostics;
  const [report, setReport] = useState<DiagnosticsReport | null>(null);
  const [text, setText] = useState<string | null>(null);
  const [preview, setPreview] = useState(false);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let live = true;
    collectDiagnostics().then(
      (got) => {
        if (!live) return;
        setReport(got.report);
        setText(got.text);
      },
      (e: unknown) => {
        console.error("diagnostics report failed", e);
        if (live) setFailed(true);
      },
    );
    return () => {
      live = false;
    };
  }, []);

  // The copy is made fresh when pressed; the preview shows the same text.
  const copyText = async () => {
    const got = await collectDiagnostics();
    setReport(got.report);
    setText(got.text);
    return got.text;
  };

  const openLogDir = () => {
    ipc.diagnostics.openLogDir().catch((e: unknown) => notify({ tone: "error", title: t.data.openFailed, message: errorMessage(e) }));
  };

  return (
    <Panel data-setting="diagnostics">
      <PanelHeader title={d.title} />
      <ul className="flex flex-col px-5 pb-2">
        <li className="border-b border-hairline py-3.5">
          <div className="flex items-center gap-4">
            <div className="min-w-0 flex-1">
              <p className="text-[13px] font-medium text-foreground">{d.info}</p>
              <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">
                <Rich text={d.infoHint} values={{ lines: <span className="numeric">{DIAGNOSTICS_LINES}</span> }} />
              </p>
            </div>
            <Button size="sm" variant="ghost" aria-expanded={preview} onClick={() => setPreview((p) => !p)}>
              <ChevronDown className={cn("transition-transform duration-150", preview && "rotate-180")} aria-hidden />
              {d.preview}
            </Button>
            <CopyButton
              label={t.services.copyInfo}
              text={copyText}
              onFail={(e) => notify({ tone: "error", title: t.services.copyFailed, message: errorMessage(e) })}
            />
          </div>
          {preview ? <LogPreview lines={text?.split("\n") ?? null} /> : null}
        </li>
        <li className="flex items-center gap-4 py-3.5">
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium text-foreground">{d.log}</p>
            <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">
              <Rich
                text={d.logHint}
                values={{ days: <span className="numeric">{report?.keepDays ?? 7}</span>, cap: <span className="numeric">{LOG_FOLDER_CAP}</span> }}
              />
            </p>
          </div>
          <span className="numeric shrink-0 text-[12px] whitespace-nowrap text-muted-foreground">
            {report ? <Rich text={d.files(report.logFiles)} values={{ count: report.logFiles, size: formatBytes(report.logBytes) }} /> : failed ? d.loadFailed : "…"}
          </span>
          <Button size="icon" variant="ghost" className="size-7" aria-label={d.openFolder} title={d.openFolder} onClick={openLogDir}>
            <FolderOpen aria-hidden />
          </Button>
        </li>
      </ul>
    </Panel>
  );
}

/** The text as it will be copied; the masks stay visible as such. */
function LogPreview({ lines }: { lines: string[] | null }) {
  return (
    <pre className="numeric mt-3 max-h-[220px] overflow-auto overscroll-contain rounded-[10px] border border-hairline bg-canvas px-3 py-2.5 text-[11px] leading-[1.65] text-muted-foreground select-text">
      {lines === null
        ? "…"
        : lines.map((line, i) => (
            <span key={i} className="block whitespace-pre">
              {maskParts(line).map((part, j) =>
                part.mask ? (
                  <span key={j} className="rounded-[3px] bg-highlight px-0.5 text-faint">
                    {part.text}
                  </span>
                ) : (
                  part.text
                ),
              )}
            </span>
          ))}
    </pre>
  );
}

// ── Roadmap & core ────────────────────────────────────────────────────────

type CoreText = Messages["settings"]["core"];

const DAY: Intl.DateTimeFormatOptions = { day: "numeric", month: "short" };
const day = (iso: string) => new Date(`${iso}T12:00:00`);

function dateRange(stage: Stage): string {
  const f = dateFormat(DAY);
  return stage.to ? f.formatRange(day(stage.from), day(stage.to)) : `${f.format(day(stage.from))} –`;
}

export function CoreSection() {
  const snapshot = useCoreStatus((s) => s.snapshot);
  const ready = snapshot.state === "ready" ? snapshot : null;
  const placeholder = snapshot.state === "loading" ? "…" : "—";
  const m = useT();
  const t = m.settings.core;
  const installed = ready?.info.version ?? null;
  const here = current();

  return (
    <Panel data-setting="core">
      <PanelHeader
        title={t.title}
        aside={
          installed ? (
            <Badge size="sm">
              <span className="numeric text-foreground">v{installed}</span>
              {t.installed}
            </Badge>
          ) : null
        }
      />
      <ol className="grid grid-cols-4 gap-x-4 gap-y-6 px-5 pt-3 pb-5 @2xl:grid-cols-[repeat(4,minmax(0,1fr))_minmax(0,1.6fr)]">
        {ROADMAP.map((stage) => (
          <StageColumn key={stage.id} stage={stage} t={t} />
        ))}
      </ol>
      {here ? (
        <>
          <NowCard step={here.step} t={t} />
          <div className="grid gap-x-10 gap-y-6 border-t border-hairline px-5 pt-4 pb-5 @2xl:grid-cols-2">
            <Upcoming stage={here.stage} t={t} />
            <Changelog stage={here.stage} installed={installed} t={t} />
          </div>
        </>
      ) : null}
      <div className="border-t border-hairline px-5 pt-3 pb-4">
        <p className="text-[12px] font-medium text-muted-foreground">{t.coreTitle}</p>
        <dl className="mt-2 grid grid-cols-[auto_minmax(0,1fr)] gap-x-8">
          <Stat term={t.eventBus}>
            {ready ? (
              <>
                {ready.core.eventBus.subscribers}
                <span className="font-sans text-muted-foreground">{t.subscribersCapacity}</span>
                {ready.core.eventBus.capacity}
              </>
            ) : (
              placeholder
            )}
          </Stat>
          <Stat term={t.dataFolder}>
            {ready ? (
              <PathActions path={ready.info.dataDir} onOpen={openDataDir} />
            ) : snapshot.state === "offline" ? (
              m.settings.data.desktopOnly
            ) : (
              placeholder
            )}
          </Stat>
        </dl>
      </div>
    </Panel>
  );
}

/** One column of the route: a bar (ink when done, one segment per step while it runs), its name, its steps. */
function StageColumn({ stage, t }: { stage: Stage; t: CoreText }) {
  const state = stageState(stage);
  const { done, total } = progress(stage);
  return (
    <li className={cn("min-w-0", state === "current" && "col-span-4 @2xl:col-span-1")}>
      {state === "current" ? (
        <SegmentBar stage={stage} />
      ) : (
        <div aria-hidden className={cn("h-[3px] rounded-full", state === "done" ? "bg-foreground/60" : "bg-track")} />
      )}
      <p className="mt-3 text-[11px] text-faint">{stage.phase ? t.phase(stage.phase) : t.step(stage.span)}</p>
      <p className="mt-0.5 truncate text-[13px] font-medium text-foreground">{t.stages[stage.id]}</p>
      <p className="numeric mt-0.5 text-[11px] text-faint">{dateRange(stage)}</p>
      {state === "current" ? (
        <p className="mt-2 flex items-center gap-2 text-[12px] text-muted-foreground">
          <span aria-hidden className="size-1.5 rounded-full bg-brand" />
          <span className="numeric">{t.steps(done, total)}</span>
          <span className="text-faint">·</span>
          {t.inProgress}
        </p>
      ) : null}
      {state === "current" ? (
        <p className="mt-1 flex flex-wrap items-center gap-x-2 text-[12px] text-muted-foreground">
          <span aria-hidden className="size-[6px] rotate-45 border border-foreground/70" />
          {t.releases}
          {stage.entries.map((e) => (!isStep(e) ? <span key={e.version} className="numeric text-foreground">v{e.version}</span> : null))}
        </p>
      ) : (
        <ul className="mt-2 hidden flex-col gap-1 text-[12px] leading-snug text-muted-foreground @2xl:flex">
          {stage.entries.filter(isStep).map((s) => (
            <li key={s.id}>
              {t.roadmap[s.id]}
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

/** The running stage: ink up to what shipped, brand for the step at hand (with a dot), track ahead. */
function SegmentBar({ stage }: { stage: Stage }) {
  const { done, total } = progress(stage);
  const at = (n: number) => `${(n / total) * 100}%`;
  return (
    <div aria-hidden className="relative h-[3px] rounded-full bg-track">
      <span className="absolute inset-y-0 left-0 rounded-l-full bg-foreground/60" style={{ width: at(done) }} />
      <span className="absolute inset-y-0 bg-brand" style={{ left: at(done), width: at(1) }} />
      <span
        className="absolute top-1/2 size-[7px] -translate-x-1/2 -translate-y-1/2 rounded-full bg-brand ring-2 ring-surface"
        style={{ left: at(done + 0.5) }}
      />
    </div>
  );
}

const TRACK = "relative before:absolute before:top-2 before:bottom-2 before:left-[6px] before:w-px";
const ROW = "grid grid-cols-[13px_40px_minmax(0,1fr)] items-baseline gap-x-2";

/** What comes next, in order, then what was put off. Empty rings: nothing has started there. */
function Upcoming({ stage, t }: { stage: Stage; t: CoreText }) {
  const steps = stage.entries.filter(isStep);
  const next = steps.filter((s) => s.state === "next");
  const later = steps.filter((s) => s.state === "later");
  return (
    <section className="min-w-0">
      <Heading title={t.next} aside={<span className="numeric">{next.length}</span>} />
      <ol className={cn("mt-2 flex flex-col", TRACK, "before:bg-hairline")}>
        {next.map((s) => (
          <UpcomingRow key={s.id} step={s} t={t} />
        ))}
      </ol>
      {later.length ? (
        <>
          <p className="mt-4 text-[11px] text-faint">{t.later}</p>
          <ol className="mt-1 flex flex-col opacity-70">
            {later.map((s) => (
              <UpcomingRow key={s.id} step={s} t={t} />
            ))}
          </ol>
        </>
      ) : null}
    </section>
  );
}

function UpcomingRow({ step, t }: { step: Step; t: CoreText }) {
  const hint = t.hints[step.id as keyof CoreText["hints"]];
  return (
    <li className={cn(ROW, "py-[5px]")}>
      <span aria-hidden className="relative mx-auto size-[7px] translate-y-[-1px] rounded-full border-[1.5px] border-faint bg-surface" />
      <span className="numeric truncate text-[11px] text-faint">{step.code}</span>
      <span className="min-w-0">
        <span className="block text-[13px] text-foreground">{t.roadmap[step.id]}</span>
        {hint ? <span className="mt-0.5 block text-[12px] leading-relaxed text-muted-foreground">{hint}</span> : null}
      </span>
    </li>
  );
}

/** The step at hand, first and alone: what it is and what it will do. */
function NowCard({ step, t }: { step: Step; t: CoreText }) {
  return (
    <div className="mx-5 mb-5 flex items-center gap-4 rounded-[9px] border border-brand bg-surface px-4 py-3.5">
      <span aria-hidden className="flex size-5 shrink-0 items-center justify-center rounded-full border border-brand">
        <span className="size-2 rounded-full bg-brand" />
      </span>
      <div className="min-w-0 flex-1">
        <p className="flex flex-wrap items-baseline gap-x-2 text-[11px] text-muted-foreground">
          <span className="font-medium text-foreground">{t.now}</span>
          <span className="text-faint">·</span>
          <span className="numeric">{step.code}</span>
        </p>
        <p className="mt-0.5 text-[15px] font-semibold tracking-[-0.01em] text-foreground">{t.roadmap[step.id]}</p>
        <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">{t.hints[step.id as keyof CoreText["hints"]]}</p>
      </div>
    </div>
  );
}

/** Shipped steps, newest first, under the release that carried them; the newest ones wait for a version. */
function Changelog({ stage, installed, t }: { stage: Stage; installed: string | null; t: CoreText }) {
  const groups: { release: { version: string; date: string } | null; steps: Step[] }[] = [{ release: null, steps: [] }];
  for (const e of [...stage.entries].reverse()) {
    if (!isStep(e)) groups.push({ release: e, steps: [] });
    else if (e.state === "done") groups[groups.length - 1]?.steps.push(e);
  }
  const { done } = progress(stage);
  return (
    <section className="min-w-0">
      <Heading title={t.shipped} aside={<span className="numeric">{done}</span>} />
      <ol className={cn("mt-2 flex flex-col", TRACK, "before:bg-hairline-strong")}>
        {groups.map((g) =>
          g.release === null && g.steps.length === 0 ? null : (
            <li key={g.release?.version ?? "unreleased"} className="flex flex-col">
              <div className={cn(ROW, "items-center py-2")}>
                <span
                  aria-hidden
                  className={cn(
                    "relative mx-auto size-[9px] rotate-45 rounded-[2px] border bg-surface",
                    g.release ? "border-foreground/70" : "border-faint",
                  )}
                />
                <span className="col-span-2 flex min-w-0 items-center gap-2 text-[12px]">
                  {g.release ? (
                    <>
                      <span className="numeric font-medium text-foreground">v{g.release.version}</span>
                      <span className="numeric text-faint">{dateFormat(DAY).format(day(g.release.date))}</span>
                      {g.release.version === installed ? <Badge size="sm">{t.installed}</Badge> : null}
                    </>
                  ) : (
                    <span className="text-muted-foreground">{t.unreleased}</span>
                  )}
                  <span aria-hidden className="h-px min-w-4 flex-1 bg-hairline" />
                </span>
              </div>
              <ol className="flex flex-col">
                {g.steps.map((s) => (
                  <li key={s.id} className={cn(ROW, "py-[3px]")}>
                    <span aria-hidden className="relative mx-auto size-[7px] translate-y-[-1px] rounded-full bg-foreground/55" />
                    <span className="numeric truncate text-[11px] text-faint">{s.code}</span>
                    <span className="truncate text-[13px] text-muted-foreground">{t.roadmap[s.id]}</span>
                  </li>
                ))}
              </ol>
            </li>
          ),
        )}
      </ol>
    </section>
  );
}

function Heading({ title, aside }: { title: string; aside: ReactNode }) {
  return (
    <div className="flex items-baseline justify-between gap-3 text-[12px]">
      <h3 className="font-medium text-foreground">{title}</h3>
      <span className="text-faint">{aside}</span>
    </div>
  );
}

function Stat({ term, children }: { term: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="numeric mt-1 truncate text-[13px] text-foreground">
        {children}
      </dd>
    </div>
  );
}
