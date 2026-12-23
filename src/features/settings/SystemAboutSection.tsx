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
                <Rich text={d.infoHint} values={{ lines: <span className="tabular-nums">{DIAGNOSTICS_LINES}</span> }} />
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
                values={{ days: <span className="tabular-nums">{report?.keepDays ?? 7}</span>, cap: <span className="numeric">{LOG_FOLDER_CAP}</span> }}
              />
            </p>
          </div>
          <span className="tabular-nums shrink-0 text-[12px] whitespace-nowrap text-muted-foreground">
            {report ? <Rich text={d.files(report.logFiles)} values={{ count: report.logFiles, size: <span className="numeric">{formatBytes(report.logBytes)}</span> }} /> : failed ? d.loadFailed : "…"}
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
      <ol className="grid grid-cols-5 gap-x-3 px-5 pt-2 pb-4">
        {ROADMAP.map((stage) => (
          <StageCell key={stage.id} stage={stage} t={t} />
        ))}
      </ol>
      {here ? <NowRow stage={here.stage} step={here.step} t={t} /> : null}
      <div className="border-t border-hairline px-5 pt-3 pb-4">
        <p className="text-[12px] font-medium text-muted-foreground">{t.coreTitle}</p>
        <dl className="mt-2 grid grid-cols-[auto_minmax(0,1fr)] gap-x-8">
          <Stat term={t.eventBus}>
            {ready ? (
              <>
                {ready.core.eventBus.subscribers}
                <span className="text-muted-foreground">{t.subscribersCapacity}</span>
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

/** One stage of the route: a bar (ink when done, ink up to where it is while it runs), its name, its days. */
function StageCell({ stage, t }: { stage: Stage; t: CoreText }) {
  const state = stageState(stage);
  const { done, total } = progress(stage);
  return (
    <li className="min-w-0">
      <div aria-hidden className="relative h-[3px] overflow-hidden rounded-full bg-track">
        {state === "next" ? null : (
          <span className="absolute inset-y-0 left-0 rounded-full bg-foreground/60" style={{ width: `${(done / total) * 100}%` }} />
        )}
        {/* The step at hand, in the accent. */}
        {state === "current" ? (
          <span className="absolute inset-y-0 bg-brand" style={{ left: `${(done / total) * 100}%`, width: `${(1 / total) * 100}%` }} />
        ) : null}
      </div>
      <p className={cn("mt-2.5 truncate text-[13px]", state === "next" ? "text-muted-foreground" : "font-medium text-foreground")}>
        {t.stages[stage.id]}
      </p>
      <p className="tabular-nums mt-0.5 truncate text-[11px] text-faint">
        {state === "current" ? t.steps(done, total) : dateRange(stage)}
      </p>
    </li>
  );
}

/** The step at hand, one line: no card. What was put off follows it, quietly. */
function NowRow({ stage, step, t }: { stage: Stage; step: Step; t: CoreText }) {
  const hint = t.hints[step.id as keyof CoreText["hints"]];
  const later = stage.entries.filter(isStep).filter((s) => s.state === "next" || s.state === "later");
  return (
    <div className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 border-t border-hairline px-5 py-3">
      <span className="flex items-center gap-2 text-[12px] font-medium text-foreground">
        <span aria-hidden className="size-1.5 rounded-full bg-brand" />
        {t.now}
      </span>
      <p className="min-w-0 text-[13px] text-foreground">
        {t.roadmap[step.id]}
        {later.length ? (
          <span className="text-faint">
            {" · "}
            {t.later}: {later.map((s) => t.roadmap[s.id]).join(", ")}
          </span>
        ) : null}
      </p>
      {hint ? <p className="col-start-2 mt-0.5 text-[12px] leading-relaxed text-muted-foreground">{hint}</p> : null}
    </div>
  );
}

function Stat({ term, children }: { term: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="tabular-nums mt-1 truncate text-[13px] text-foreground">
        {children}
      </dd>
    </div>
  );
}
