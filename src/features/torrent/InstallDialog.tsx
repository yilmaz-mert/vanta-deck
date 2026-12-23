import {
  CircleAlert,
  CircleCheck,
  FileCheck,
  Folder,
  FolderOpen,
  LibraryBig,
  Link2Off,
  MemoryStick,
  PackageMinus,
  PackageOpen,
  RotateCcw,
  ShieldCheck,
  Trash2,
  X,
} from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { pickAndScan, requestScan } from "@/app/library";
import { notify } from "@/app/notices";
import { formatSize, receiveInstall, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Badge, badgeVariants } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { ProgressBar } from "@/components/ui/progress-bar";
import { ScanBeam } from "@/components/ui/scan-beam";
import { getT, type Messages, useT } from "@/i18n";
import { Dot, Rich } from "@/i18n/rich";
import {
  type CompletedDownload,
  type ComponentAudit,
  errorMessage,
  type InstallEngine,
  type InstallOptionsInput,
  type InstallPriority,
  type InstallProgress,
  IpcCallError,
  ipc,
  type PartialInstall,
  type ProbeReport,
  type SetupFate,
  type SetupInfo,
  type VerifyReport,
} from "@/lib/tauri";
import { formatPercent } from "@/lib/format";
import { landedElsewhere, wizardFailure } from "@/lib/install-progress";
import { cn } from "@/lib/utils";
import { everyWhileVisible } from "@/lib/visible-interval";
import {
  AdvancedDrawer,
  ComponentList,
  durationText,
  EngineLog,
  EngineProgress,
  FallbackStrip,
  PriorityPicker,
  ProbeSkeleton,
  RuntimeBadge,
} from "./InstallEngineParts";
import { TargetField, useTargetFolder } from "./InstallTarget";
import {
  buildOptions,
  canCleanPartial,
  chooseEngine,
  DEFAULT_PRIORITY,
  endKind,
  fallbackReason,
  initialSelection,
  isTight,
  type MemoryMode,
  parentFolder,
  type ProbeState,
  runButtons,
  toggleComponent,
  wizardStep,
} from "./install-options";
import { isChainBusy } from "./auto-install-view";
import { libraryLine } from "./library-game";
import { useInstalledGame } from "./use-installed-game";

/**
 * The install assistant. Nothing runs until "Kurulumu başlat": Rust finds
 * the download's own installer by id (the user picks one when there are
 * several), checks the install folder and builds the Inno Setup arguments
 * itself; another maker's installer gets none. The repack's own
 * wizard stays visible: its component page is the one reliable place to
 * untick DirectX / Visual C++, and Vanta audits the result afterwards.
 */
export function InstallDialog({ item, setupThere, onClose }: { item: CompletedDownload | null; /** Its installer is on the disk still. */ setupThere: boolean; onClose: () => void }) {
  const t = useT().torrent.install;
  const ready = item !== null && item.setups.length > 0;
  return (
    <Dialog open={ready} onOpenChange={(open) => (open ? undefined : onClose())}>
      {ready ? (
        <DialogContent title={t.title} description={item.name} size="md">
          <InstallFlow key={item.id} item={item} setupThere={setupThere} onClose={onClose} />
        </DialogContent>
      ) : null}
    </Dialog>
  );
}

function InstallFlow({ item, setupThere, onClose }: { item: CompletedDownload; setupThere: boolean; onClose: () => void }) {
  const install = useTorrents((s) => (s.install?.completedId === item.id ? s.install : null));
  if (install?.phase === "running")
    return install.engine === "arc" ? <EngineRunningView install={install} onClose={onClose} /> : <RunningView install={install} onClose={onClose} />;
  if (install) return <FinishedView item={item} install={install} setupThere={setupThere} onClose={onClose} />;
  return <SetupView item={item} onClose={onClose} />;
}

// ── Before: folder, wizard checklist, optional MD5 check ──────────────────────────────

/** Starts an install; a denied UAC prompt is a calm notice, anything else an error. */
async function startInstall(id: number, target: string, options: InstallOptionsInput): Promise<boolean> {
  try {
    // Through the same ordering as the events: a run that already ended
    // (a fast cancel) is never put back to "running" by this late reply.
    receiveInstall(await ipc.torrents.installStart(id, target, options));
    useUiStore.getState().setInstallRoot(parentFolder(target));
    return true;
  } catch (e) {
    if (e instanceof IpcCallError && e.kind === "elevationCancelled") {
      notify({ tone: "info", title: getT().torrent.install.elevationDenied, message: getT().torrent.install.elevationDeniedHint });
    } else {
      notify({ tone: "error", title: getT().torrent.install.startFailed, message: errorMessage(e) });
    }
    return false;
  }
}

function SetupView({ item, onClose }: { item: CompletedDownload; onClose: () => void }) {
  const t = useT();
  const i = t.torrent.install;
  const repack = item.kind === "repack";
  const [chosen, setChosen] = useState(0);
  const setup = item.setups[chosen] ?? item.setups[0];
  const folder = useTargetFolder(item.suggestedName);
  const { check } = folder;
  const [report, setReport] = useState<VerifyReport | null>(null);
  const [verifying, setVerifying] = useState(false);
  const [starting, setStarting] = useState(false);
  const [probe, setProbe] = useState<ProbeState>({ state: repack ? "loading" : "none" });
  const [engineChoice, setEngineChoice] = useState<InstallEngine | null>(null);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [memoryMode, setMemoryMode] = useState<MemoryMode>("auto");
  const [memoryGb, setMemoryGb] = useState(8);
  const [priority, setPriority] = useState<InstallPriority>(DEFAULT_PRIORITY);
  const after = useUiStore((s) => s.prefs.autoInstall);
  const navigate = useUiStore((s) => s.navigate);
  const probedFor = useRef<string | null>(null);

  // The probe is read-only and runs once for the first valid folder, held for
  // a moment so the skeleton does not flash.
  const validTarget = check.state === "ok" ? check.target.path : null;
  useEffect(() => {
    if (!repack || validTarget === null || probedFor.current !== null) return;
    probedFor.current = validTarget;
    let gone = false;
    let answered = false;
    const hold = new Promise((resolve) => window.setTimeout(resolve, 600 + Math.random() * 300));
    Promise.all([ipc.torrents.installProbe(item.id, validTarget), hold])
      .then(([report]) => {
        answered = true;
        if (gone) return;
        setSelected(initialSelection(report));
        if (report.memory.autoLimitGb !== null) setMemoryGb(report.memory.autoLimitGb);
        setProbe({ state: "ready", report });
      })
      .catch((e: unknown) => {
        answered = true;
        if (!gone) setProbe({ state: "error", message: errorMessage(e) });
      });
    return () => {
      gone = true;
      // Cancelled before it answered (folder edited, strict mode): probe again.
      if (!answered) probedFor.current = null;
    };
  }, [validTarget, item.id, repack]);

  const engine: InstallEngine = engineChoice ?? chooseEngine(probe, item.engineFailed);
  const probeReport: ProbeReport | null = probe.state === "ready" ? probe.report : null;
  const fallback = fallbackReason(probe);

  const verify = async () => {
    if (verifying) return;
    setVerifying(true);
    setReport(null);
    try {
      setReport(await ipc.torrents.verifySetup(item.id));
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.install.verifyFailed, message: errorMessage(e) });
    } finally {
      setVerifying(false);
    }
  };

  const start = async () => {
    if (check.state !== "ok" || starting) return;
    setStarting(true);
    try {
      const options = buildOptions(engine, probeReport, selected, { mode: memoryMode, limitGb: memoryGb }, priority, after);
      await startInstall(item.id, check.target.path, { ...options, setup: setup?.relativePath ?? null });
    } finally {
      setStarting(false);
    }
  };

  const badReport = report !== null && (report.corrupt > 0 || report.missing > 0 || report.rejected > 0);

  return (
    <>
      <DialogBody className="space-y-5">
        {item.setups.length > 1 ? (
          <SetupChoice setups={item.setups} chosen={chosen} onChoose={setChosen} />
        ) : (
          <p className="flex min-w-0 items-center gap-2 text-[12px] text-muted-foreground">
            <PackageOpen className="size-4 shrink-0 text-brand" aria-hidden />
            <span className="numeric truncate select-text" title={setup?.relativePath}>
              {setup?.relativePath}
            </span>
            <span className="numeric ml-auto shrink-0 text-faint">{formatSize(item.totalBytes)}</span>
          </p>
        )}

        <TargetField
          folder={folder}
          label={i.target}
          pickTitle={i.pickFolder}
          note={({ freeBytes, exists }) => {
            const outputBytes = probeReport?.outputBytes ?? null;
            const tight = isTight(freeBytes, item.totalBytes, outputBytes);
            return {
              warn: tight,
              content: (
                <>
                  <span>
                    <Rich text={i.freeSpace("{free}")} values={{ free: freeBytes === null ? i.unknown : <span className="numeric">{formatSize(freeBytes)}</span> }} />
                  </span>
                  <span className="text-faint">{exists ? i.folderExists : i.folderNew}</span>
                  {tight ? <span className="tabular-nums">{outputBytes === null ? i.tight(formatSize(item.totalBytes)) : i.tooTight(formatSize(outputBytes))}</span> : null}
                </>
              ),
            };
          }}
        />

        {probe.state === "loading" && check.state === "ok" ? <ProbeSkeleton /> : null}
        {fallback !== null ? <FallbackStrip reason={fallback} /> : item.engineFailed && probeReport && engine === "wizard" ? <FallbackStrip reason="failedBefore" /> : null}
        {/* Above the lists: a ticked box that deletes must be seen without scrolling. */}
        {probe.state !== "loading" ? <AfterInstallBoxes wipes={engine === "arc"} setupBytes={item.totalBytes} disabled={starting} /> : null}
        {engine === "arc" && probeReport ? (
          <>
            <p className="flex items-start gap-2 text-[12px] leading-relaxed text-muted-foreground">
              <PackageOpen className="mt-px size-3.5 shrink-0 text-brand" aria-hidden />
              {i.engine.vantaHint}
            </p>
            <ComponentList report={probeReport} selected={selected} onToggle={(name) => setSelected((cur) => toggleComponent(probeReport, cur, name))} />
            <RuntimeBadge
              report={probeReport}
              onMaintenance={() => {
                navigate("maintenance");
                onClose();
              }}
            />
          </>
        ) : null}
        {probe.state !== "loading" ? <PriorityPicker engine={engine} value={priority} onChange={setPriority} /> : null}
        {probeReport && fallback === null ? (
          <AdvancedDrawer
            report={probeReport}
            memoryMode={memoryMode}
            memoryGb={memoryGb}
            onMemoryMode={setMemoryMode}
            onMemoryGb={setMemoryGb}
            wizard={engine === "wizard"}
            onWizard={(w) => setEngineChoice(w ? "wizard" : "arc")}
          />
        ) : null}
        {engine === "wizard" && probe.state !== "loading" ? <WizardChecklist repack={repack} inno={setup?.inno === true} several={item.setups.length > 1} /> : null}

        {setup?.hasMd5 ? (
          <VerifySection
            completedId={item.id}
            title={i.verifyTitle}
            hint={i.verifyHint}
            disabled={starting}
            verifying={verifying}
            report={report}
            onVerify={() => void verify()}
          />
        ) : repack ? (
          <p className="text-[12px] text-faint">{i.noMd5}</p>
        ) : null}

        <p className="flex items-start gap-2 border-t border-hairline pt-4 text-[12px] leading-relaxed text-muted-foreground">
          <ShieldCheck className="mt-px size-4 shrink-0" aria-hidden />
          {i.safety}
        </p>
      </DialogBody>
      <DialogFooter className="justify-end">
        <Button variant="ghost" onClick={onClose} disabled={starting}>
          {t.common.cancel}
        </Button>
        <Button variant="primary" onClick={() => void start()} disabled={check.state !== "ok" || probe.state === "loading" || starting || verifying}>
          {starting ? <VantaLoader size={16} tone="mono" /> : <PackageOpen />}
          {badReport ? i.installAnyway : engine === "arc" ? i.engine.start : i.start}
        </Button>
      </DialogFooter>
    </>
  );
}

/** What follows a good install; the same remembered boxes as "Bitince kur" has. Nothing checks what a wizard installed: its download stays. */
function AfterInstallBoxes({ wipes, setupBytes, disabled }: { wipes: boolean; setupBytes: number; disabled: boolean }) {
  const t = useT().torrent;
  const prefs = useUiStore((s) => s.prefs.autoInstall);
  const setPrefs = useUiStore((s) => s.setAutoInstall);
  return (
    <div className="flex flex-col gap-3 rounded-xl border border-card-border px-4 py-3.5">
      {wipes ? (
        <CheckRow
          label={t.install.wipe}
          hint={t.install.wipeHint}
          value={formatSize(setupBytes)}
          checked={prefs.wipeSetup}
          onChange={(wipeSetup) => setPrefs({ wipeSetup })}
          disabled={disabled}
        />
      ) : null}
      <CheckRow label={t.auto.shortcut} hint={t.auto.shortcutHint} checked={prefs.shortcut} onChange={(shortcut) => setPrefs({ shortcut })} disabled={disabled} />
    </div>
  );
}

function CheckRow({
  label,
  hint,
  value,
  checked,
  onChange,
  disabled,
}: {
  label: string;
  hint: string;
  value?: string;
  checked: boolean;
  onChange: (on: boolean) => void;
  disabled: boolean;
}) {
  return (
    <label className="flex cursor-pointer items-start gap-3">
      <input type="checkbox" className="mt-0.5 size-4 shrink-0 accent-brand" checked={checked} onChange={() => onChange(!checked)} disabled={disabled} />
      <span className="min-w-0 flex-1">
        <span className="block text-[13px] text-foreground">{label}</span>
        <span className="mt-0.5 block text-[12px] leading-relaxed text-muted-foreground">{hint}</span>
      </span>
      {value !== undefined ? <span className="numeric mt-0.5 shrink-0 text-[12px] text-muted-foreground">{value}</span> : null}
    </label>
  );
}

/** Several installers in one download (GOG: the game and its extras): which one runs now. */
function SetupChoice({ setups, chosen, onChoose }: { setups: readonly SetupInfo[]; chosen: number; onChoose: (index: number) => void }) {
  const i = useT().torrent.install;
  return (
    <fieldset className="min-w-0 rounded-xl border border-card-border px-4 py-3.5">
      <legend className="sr-only">{i.chooseSetup}</legend>
      <p className="text-[13px] font-medium text-foreground" aria-hidden>
        {i.chooseSetup}
      </p>
      <div className="mt-2 max-h-40 overflow-y-auto">
        {setups.map((s, index) => (
          <label key={s.relativePath} className="flex min-w-0 cursor-pointer items-center gap-2.5 py-1 text-[12px]">
            <input type="radio" name="install-setup" checked={index === chosen} onChange={() => onChoose(index)} className="size-3.5 shrink-0 accent-brand" />
            <span className="numeric min-w-0 flex-1 truncate text-foreground" title={s.relativePath}>
              {s.relativePath}
            </span>
            <span className="numeric shrink-0 text-faint">{formatSize(s.bytes)}</span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}

/** What to do in the installer's own window; Vanta cannot do these for you. */
function WizardChecklist({ repack, inno, several }: { repack: boolean; inno: boolean; several: boolean }) {
  const i = useT().torrent.install;
  return (
    <div className="rounded-xl border border-card-border px-4 py-3.5">
      <p className="text-[13px] font-medium text-foreground">{i.wizard}</p>
      <ul className="mt-2.5 space-y-2 text-[12px] leading-relaxed text-muted-foreground">
        {inno ? null : <ChecklistRow icon={<Folder />}>{i.pickSameFolder}</ChecklistRow>}
        {inno && !repack ? <ChecklistRow icon={<Folder />}>{i.folderSet}</ChecklistRow> : null}
        {several ? <ChecklistRow icon={<PackageOpen />}>{i.gameFirst}</ChecklistRow> : null}
        {repack ? (
          <ChecklistRow icon={<PackageMinus />}>
            <Rich
              text={i.untickRedist}
              values={{
                directx: <span className="text-foreground">DirectX</span>,
                vc: <span className="text-foreground">Visual C++</span>,
                physx: <span className="text-foreground">PhysX</span>,
              }}
            />
          </ChecklistRow>
        ) : null}
        {inno ? (
          <ChecklistRow icon={<Link2Off />}>
            <Rich text={i.shortcutsOff} values={{ switches: <span className="numeric">/NOICONS /TASKS=""</span> }} />
          </ChecklistRow>
        ) : null}
        {repack && inno ? (
          <>
            <ChecklistRow icon={<MemoryStick />}>{i.ramLimit}</ChecklistRow>
            <ChecklistRow icon={<FileCheck />}>{i.quickSfv}</ChecklistRow>
          </>
        ) : null}
      </ul>
    </div>
  );
}

function ChecklistRow({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <li className="flex items-start gap-2.5">
      <span className="mt-px shrink-0 text-faint [&_svg]:size-3.5" aria-hidden>
        {icon}
      </span>
      <span>{children}</span>
    </li>
  );
}

function VerifySection({
  completedId,
  title,
  hint,
  verifying,
  report,
  onVerify,
  disabled = false,
}: {
  completedId: number;
  title: string;
  hint: string;
  verifying: boolean;
  report: VerifyReport | null;
  onVerify: () => void;
  disabled?: boolean;
}) {
  const t = useT();
  const i = t.torrent.install;
  const progress = useTorrents((s) => (s.verify?.completedId === completedId ? s.verify : null));
  const ratio = progress && progress.bytesTotal > 0 ? progress.bytesDone / progress.bytesTotal : 0;
  return (
    <div className="relative overflow-hidden rounded-xl border border-card-border px-4 py-3.5">
      <ScanBeam active={verifying} />
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-medium text-foreground">{title}</p>
          <p className="mt-0.5 text-[12px] text-muted-foreground">{hint}</p>
        </div>
        <Button size="sm" onClick={onVerify} disabled={disabled || verifying}>
          {verifying ? <VantaLoader size={14} value={ratio} /> : <ShieldCheck />}
          {report ? i.reverify : i.verify}
        </Button>
      </div>
      {verifying ? <ProgressBar className="mt-3" label={title} value={progress ? ratio : null} state="neutral" /> : null}
      {verifying && progress ? (
        <p className="tabular-nums mt-2 flex min-w-0 items-center gap-3 text-[12px] text-muted-foreground">
          <span className="numeric shrink-0 text-foreground">{formatPercent(ratio)}</span>
          <span className="shrink-0">
            <Rich
              text={i.filesProgress(progress.filesDone, progress.filesTotal, "{done}", "{total}")}
              values={{ done: <span className="numeric">{formatSize(progress.bytesDone)}</span>, total: <span className="numeric">{formatSize(progress.bytesTotal)}</span> }}
            />
          </span>
          <span className="numeric min-w-0 truncate text-faint" title={progress.current}>
            {progress.current}
          </span>
        </p>
      ) : null}
      {report && !verifying ? <VerifyResult report={report} /> : null}
    </div>
  );
}

function VerifyResult({ report }: { report: VerifyReport }) {
  const i = useT().torrent.install;
  if (report.noManifest) return <p className="mt-3 text-[12px] text-warning">{i.manifestUnreadable}</p>;
  const clean = report.corrupt === 0 && report.missing === 0 && report.rejected === 0;
  return (
    <div className="mt-3">
      <dl className="tabular-nums flex flex-wrap gap-2 text-[12px]">
        <Count label={i.ok} value={report.ok} />
        <Count label={i.corrupt} value={report.corrupt} bad />
        <Count label={i.missing} value={report.missing} bad />
        {report.rejected > 0 ? <Count label={i.rejected} value={report.rejected} bad /> : null}
      </dl>
      {clean ? (
        <p className="mt-2 text-[12px] text-muted-foreground">{i.allMatch}</p>
      ) : (
        <div className="mt-2 text-[12px] text-warning">
          <p>{i.badFiles}</p>
          {report.problems.length > 0 ? (
            <ul className="numeric mt-1.5 max-h-24 overflow-y-auto text-faint select-text">
              {report.problems.slice(0, 12).map((p) => (
                <li key={p} className="truncate" title={p}>
                  {p}
                </li>
              ))}
            </ul>
          ) : null}
        </div>
      )}
    </div>
  );
}

function Count({ label, value, bad = false }: { label: string; value: number; bad?: boolean }) {
  return (
    <div className={badgeVariants({ tone: bad && value > 0 ? "warning" : "neutral" })}>
      <dt>{label}</dt>
      <dd className="font-medium text-foreground">{value}</dd>
    </div>
  );
}

// ── While setup.exe runs ──────────────────────────────────────────────────

function Stat({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <p className="text-[12px] text-faint">{label}</p>
      <p className="numeric -mb-1 mt-1 truncate pb-1 text-[15px] leading-none font-medium text-foreground">{children}</p>
    </div>
  );
}

/** The engine run: progress, "İptal Et", and leaving it to run (its card, the sidebar and the tray go on showing it). */
function EngineRunningView({ install, onClose }: { install: InstallProgress; onClose: () => void }) {
  const t = useT();
  const i = t.torrent.install;
  const [cancelling, setCancelling] = useState(false);
  const buttons = runButtons(install);
  const cancel = async () => {
    if (cancelling || install.cancelRequested) return;
    setCancelling(true);
    try {
      receiveInstall(await ipc.torrents.installCancel(install.completedId));
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.install.engine.cancelFailed, message: errorMessage(e) });
    } finally {
      setCancelling(false);
    }
  };
  return (
    <>
      <DialogBody>
        <EngineProgress install={install} />
      </DialogBody>
      <DialogFooter className="justify-end">
        {buttons.cancel ? (
          <Button onClick={() => void cancel()} disabled={buttons.cancelDisabled || cancelling}>
            {buttons.cancelDisabled ? <VantaLoader size={16} tone="mono" /> : <X aria-hidden />}
            {i.engine.cancel}
          </Button>
        ) : null}
        <Button variant="primary" onClick={onClose}>
          {install.cancelRequested ? t.common.close : i.closeKeepsRunning}
        </Button>
      </DialogFooter>
    </>
  );
}

/** After this long the user may stop following a run ("Takibi bırak"). */
const DISMISS_AFTER_SECS = 10;

function elapsed(i: Messages["torrent"]["install"], since: number, now: number): string {
  const secs = Math.max(0, Math.floor(now / 1000 - since));
  const m = Math.floor(secs / 60);
  return m > 0 ? i.elapsedMinutes(m, secs % 60) : i.elapsedSeconds(secs);
}

function RunningView({ install, onClose }: { install: InstallProgress; onClose: () => void }) {
  const i = useT().torrent.install;
  // Its own clock: the duration keeps counting and the escape appears even
  // if no snapshot arrives any more.
  const [now, setNow] = useState(() => Date.now());
  const [dismissing, setDismissing] = useState(false);
  useEffect(() => everyWhileVisible(() => setNow(Date.now()), 1000), []);
  const canDismiss = now / 1000 - install.startedAt >= DISMISS_AFTER_SECS;

  const dismiss = async () => {
    if (dismissing) return;
    setDismissing(true);
    try {
      receiveInstall(await ipc.torrents.installDismiss(install.completedId));
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.install.dismissFailed, message: errorMessage(e) });
      setDismissing(false);
    }
  };

  return (
    <>
      <DialogBody>
        <div className="relative overflow-hidden rounded-xl border border-card-border px-5 py-4">
          <ScanBeam active />
          <div className="flex items-center gap-4">
            <VantaLoader size={36} label={i.running} />
            <div className="min-w-0">
              <p className="text-[15px] font-medium text-foreground">{i.wizardOpen}</p>
              <p className="mt-0.5 text-[12px] text-muted-foreground">{i.wizardOpenHint}</p>
            </div>
          </div>
          <div className="mt-4 grid grid-cols-3 gap-4">
            <Stat label={i.written}>{formatSize(install.writtenBytes)}</Stat>
            <Stat label={i.duration}>{elapsed(i, install.startedAt, now)}</Stat>
            <Stat label={i.process}>{install.elevated ? <span className="font-sans">{i.elevated}</span> : install.pid !== null ? `PID ${install.pid}` : "—"}</Stat>
          </div>
          <p className="numeric mt-4 truncate text-[12px] text-faint select-text" title={install.target}>
            {install.target}
          </p>
          {install.redistRunning ? (
            <p className="mt-3 flex items-start gap-1.5 text-[12px] leading-relaxed text-warning">
              <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
              {i.redistRunning}
            </p>
          ) : null}
          {install.fileCheckOpen ? (
            <p className="mt-3 flex items-start gap-1.5 text-[12px] leading-relaxed text-muted-foreground">
              <FileCheck className="mt-px size-3.5 shrink-0" aria-hidden />
              {i.fileCheckOpen}
            </p>
          ) : null}
        </div>
      </DialogBody>
      <DialogFooter className="justify-end">
        {canDismiss ? (
          <Button variant="ghost" className="mr-auto" onClick={() => void dismiss()} disabled={dismissing} title={i.dismissHint}>
            {i.dismiss}
          </Button>
        ) : null}
        <Button onClick={onClose}>{i.closeKeepsRunning}</Button>
      </DialogFooter>
    </>
  );
}

// ── After: how it ended; add to library, verify, free the setup files ──

function cancelText(i: Messages["torrent"]["install"], code: number | null): string {
  if (code === 2) return i.cancelledWizard;
  if (code === 5) return i.cancelledRunning;
  return i.rolledBack;
}

function FinishedView({ item, install, setupThere, onClose }: { item: CompletedDownload; install: InstallProgress; setupThere: boolean; onClose: () => void }) {
  const t = useT();
  const i = t.torrent.install;
  const [confirmClean, setConfirmClean] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [report, setReport] = useState<VerifyReport | null>(null);
  const [verifying, setVerifying] = useState(false);
  const phase = install.phase === "running" ? "uncertain" : install.phase;
  const kind = endKind(install);
  const engineRun = install.engine === "arc";
  const e = i.engine;
  const [cleaningPartial, setCleaningPartial] = useState(false);
  /** What cleaning up would delete, while the user is asked. */
  const [partial, setPartial] = useState<PartialInstall | null>(null);
  const [retrying, setRetrying] = useState(false);
  const installed = phase === "completed" || phase === "uncertain";
  const empty = install.writtenBytes === 0;
  const stuck = install.report?.unpackFailure ?? null;
  const wizard = wizardStep(install);
  /** Whether the setup files themselves are whole: the first question after a failure. */
  const canCheckDownload = phase === "failed" && kind !== "interrupted" && item.present && item.setups[0]?.hasMd5 === true;
  const asking = partial !== null || confirmClean;
  const chain = item.autoInstall;
  /** The library's answer is still to come (a planned install's own chain waits for it). */
  const askingLibrary = phase === "completed" && (install.planned ? chain !== null && isChainBusy(chain.stage) : install.library === null);
  const game = useInstalledGame(installed ? install.target : null, item.suggestedName, install.gameId ?? chain?.gameId);
  const line = libraryLine({ ...install, library: install.library ?? chain?.library ?? null }, game, askingLibrary, chain?.stop === "verifyFailed");
  const elsewhere = landedElsewhere(install);
  // Files that failed the engine's own check were never going to be followed by the deletion.
  const fate = phase === "completed" && line !== "damaged" && (install.setupFate !== "waiting" || askingLibrary) ? install.setupFate : null;
  /** The game is about to be checked, or is: the record is not to be touched until the setup files are seen to. */
  const settling = fate === "waiting" || fate === "checking";
  const wiped = fate === "deleted";

  const addToLibrary = () => {
    onClose();
    requestScan(install.target, true);
  };

  const pickFolder = () => {
    onClose();
    void pickAndScan();
  };

  const verify = async () => {
    if (verifying) return;
    setVerifying(true);
    setReport(null);
    try {
      setReport(await (installed ? ipc.torrents.verifyInstalled(item.id) : ipc.torrents.verifySetup(item.id)));
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.install.verifyFailed, message: errorMessage(e) });
    } finally {
      setVerifying(false);
    }
  };

  const clean = async () => {
    if (cleaning) return;
    setCleaning(true);
    try {
      const { freed } = await ipc.torrents.deleteSetup(item.id);
      notify({ tone: "success", title: getT().torrent.install.cleaned(formatSize(freed)), message: getT().torrent.install.gameUntouched });
      onClose();
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.install.cleanFailed, message: errorMessage(e) });
      setCleaning(false);
    }
  };

  const retry = () => useTorrents.setState({ install: null });

  /** Reads what would go and shows it; nothing is deleted yet. */
  const askCleanPartial = async () => {
    if (cleaningPartial) return;
    setCleaningPartial(true);
    try {
      setPartial(await ipc.torrents.installPartialInfo(install.completedId));
    } catch (err) {
      notify({ tone: "error", title: getT().torrent.install.engine.partialReadFailed, message: errorMessage(err) });
    } finally {
      setCleaningPartial(false);
    }
  };

  const cleanPartial = async (folder: string) => {
    if (cleaningPartial) return;
    setCleaningPartial(true);
    try {
      const freed = await ipc.torrents.installCleanPartial(install.completedId);
      notify({ tone: "success", title: getT().torrent.install.engine.partialCleaned(formatSize(freed)), message: folder });
      // The cleaned run is over; the next open starts from the setup page.
      useTorrents.setState({ install: null });
    } catch (err) {
      notify({ tone: "error", title: getT().torrent.install.engine.partialCleanFailed, message: errorMessage(err) });
      setCleaningPartial(false);
    }
  };

  const retryWithWizard = async () => {
    if (retrying) return;
    setRetrying(true);
    try {
      if (!(await startInstall(item.id, install.target, { engine: "wizard", shortcut: useUiStore.getState().prefs.autoInstall.shortcut }))) setRetrying(false);
    } catch {
      setRetrying(false);
    }
  };

  const busy = cleaningPartial || retrying || verifying;
  const wizardButton = (
    <Button variant={wizard === "recommended" ? "primary" : "secondary"} onClick={() => void retryWithWizard()} disabled={busy}>
      {retrying ? <VantaLoader size={16} tone="mono" /> : <PackageOpen />}
      {e.retryWizard}
    </Button>
  );

  return (
    <>
      <DialogBody className="space-y-4">
        <div className="rounded-xl border border-card-border px-5 py-4">
          <p className="flex items-center gap-2 text-[15px] font-medium text-foreground">
            {phase === "completed" ? <CircleCheck className="size-4 shrink-0 text-foreground" aria-hidden /> : null}
            {phase === "failed" ? <CircleAlert className="size-4 shrink-0 text-destructive" aria-hidden /> : null}
            {install.dismissed ? i.dismissedTitle : kind === "interrupted" ? e.interruptedTitle : engineRun && phase === "uncertain" ? e.uncertainTitle : phase === "failed" && stuck ? e.unpackTitle : elsewhere ? i.titles.uncertain : i.titles[phase]}
            {kind === "interrupted" ? (
              <Badge tone="warning" size="sm">
                {e.interrupted}
              </Badge>
            ) : null}
            {install.exitCode !== null && phase !== "completed" && !engineRun && !elsewhere ? (
              <span className="tabular-nums ml-auto text-[12px] font-normal text-faint">{i.exitCode(install.exitCode)}</span>
            ) : null}
          </p>
          <p className="mt-1 truncate text-[12px] text-muted-foreground select-text" title={install.target}>
            <Rich
              text={i.writtenTo("{size}", "{target}")}
              values={{ size: <span className="numeric">{formatSize(install.writtenBytes)}</span>, target: <span className="numeric">{install.target}</span> }}
            />
          </p>
          {kind === "interrupted" ? (
            <p className="mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-warning">
              <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
              {e.interruptedHint}
            </p>
          ) : null}
          {kind !== "interrupted" && phase === "cancelled" ? (
            <p className="mt-2 text-[12px] leading-relaxed text-muted-foreground">
              {elsewhere
                ? t.torrent.notices.installElsewhere(item.suggestedName)
                : engineRun
                  ? `${install.percent !== null ? e.cancelledAt(formatPercent(install.percent / 100)) : i.rolledBack} ${install.partialCleanable || !empty ? e.cancelledHint : ""}`.trim()
                  : `${cancelText(i, install.exitCode)}${!empty ? i.leftovers : ""}`}
            </p>
          ) : null}
          {kind !== "interrupted" && phase === "failed" ? (
            <p className="mt-2 text-[13px] leading-relaxed text-foreground">
              {stuck
                ? e.unpackBody(stuck.archive, stuck.audio)
                : engineRun
                  ? `${e.failed} ${e.failedHint}`
                  : `${wizardFailure(i, install.exitCode)}${canCheckDownload ? i.failedHint : ""}`}
            </p>
          ) : null}
          {kind !== "interrupted" && phase === "uncertain" ? (
            <p className="mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-warning">
              <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
              {install.dismissed ? i.dismissedHint : engineRun ? e.uncertain : i.uncertainHint}
            </p>
          ) : null}
          {line === "damaged" ? (
            <p className="mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-warning">
              <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
              {i.library.damaged}
            </p>
          ) : line !== null ? (
            <p className="mt-2 text-[12px] leading-relaxed text-muted-foreground">{i.library[line]}</p>
          ) : null}
          {engineRun && install.report ? (
            <>
              {phase === "completed" ? (
                <p className="tabular-nums mt-2 text-[12px] text-foreground"><Rich text={e.completedSummary(install.report.filesOk, "{time}")} values={{ time: <span className="numeric">{durationText(i, install.report.secs)}</span> }} /></p>
              ) : null}
              <EngineLog report={install.report} />
            </>
          ) : null}
          {installed && install.components ? <ComponentLine audit={install.components} /> : null}
        </div>
        {fate !== null ? <SetupFateRow completedId={item.id} fate={fate} freed={install.setupFreed} /> : null}
        {installed && install.hasInstalledManifest && !settling && !wiped ? (
          <VerifySection
            completedId={item.id}
            title={i.verifyInstalledTitle}
            hint={i.verifyInstalledHint}
            verifying={verifying}
            report={report}
            onVerify={() => void verify()}
          />
        ) : null}
        {!asking && canCleanPartial(install) ? (
          <ActionRow title={e.partialRow} value={empty ? null : formatSize(install.writtenBytes)}>
            <Button size="sm" onClick={() => void askCleanPartial()} disabled={cleaningPartial || retrying}>
              {cleaningPartial ? <VantaLoader size={14} tone="mono" /> : <Trash2 />}
              {i.clean}
            </Button>
          </ActionRow>
        ) : null}
        {!asking && canCheckDownload ? (
          <VerifySection
            completedId={item.id}
            title={i.checkDownloadTitle}
            hint={i.checkDownloadHint}
            verifying={verifying}
            report={report}
            onVerify={() => void verify()}
          />
        ) : null}
        {/* Not for a damaged game: installing it again needs them. */}
        {!asking && installed && item.present && line !== "damaged" && fate !== "damaged" && !settling && !wiped ? (
          <ActionRow title={i.setupFiles} value={formatSize(item.totalBytes)}>
            <Button
              size="icon"
              variant="ghost"
              onClick={() => void ipc.torrents.openCompletedFolder(item.id).catch(() => {})}
              aria-label={i.openDownloadFolder}
              title={i.openDownloadFolder}
            >
              <FolderOpen />
            </Button>
            <Button size="sm" onClick={() => setConfirmClean(true)} disabled={verifying}>
              <Trash2 />
              {i.clean}
            </Button>
          </ActionRow>
        ) : null}
        {confirmClean ? (
          <div className="rounded-xl border border-warning/40 bg-warning/10 px-5 py-4 text-[13px] leading-relaxed text-foreground">
            <Rich
              text={phase === "completed" && game === null ? i.cleanBodyKept : i.cleanBody}
              values={{
                files: <span className="tabular-nums">{item.fileCount}</span>,
                size: <span className="numeric">{formatSize(item.totalBytes)}</span>,
                target: <span className="numeric">{install.target}</span>,
              }}
            />
          </div>
        ) : null}
        {partial ? <PartialQuestion partial={partial} maybeFinished={phase === "uncertain"} /> : null}
      </DialogBody>
      {/* At most three actions on one line; the recommended one is the filled one on the right. */}
      <DialogFooter className="justify-end">
        {partial ? (
          <>
            <Button variant="ghost" autoFocus onClick={() => setPartial(null)} disabled={cleaningPartial}>
              {t.common.back}
            </Button>
            <Button variant="danger" onClick={() => void cleanPartial(partial.target)} disabled={cleaningPartial}>
              {cleaningPartial ? <VantaLoader size={16} tone="mono" /> : <Trash2 />}
              {e.yesCleanPartial}
            </Button>
          </>
        ) : confirmClean ? (
          <>
            <Button variant="ghost" onClick={() => setConfirmClean(false)} disabled={cleaning}>
              {t.common.back}
            </Button>
            <Button variant="danger" onClick={() => void clean()} disabled={cleaning}>
              {cleaning ? <VantaLoader size={16} tone="mono" /> : <Trash2 />}
              {i.yesClean}
            </Button>
          </>
        ) : line === "damaged" ? (
          <>
            <Button onClick={addToLibrary} disabled={empty || verifying}>
              <LibraryBig />
              {i.addToLibrary}
            </Button>
            <Button variant="primary" onClick={retry} disabled={verifying}>
              <RotateCcw />
              {i.reinstall}
            </Button>
          </>
        ) : installed ? (
          <>
            {/* Not while the library is asked: its answer would bring this result back over the setup page. */}
            {wiped || !setupThere ? null : (
              <Button variant="ghost" className="mr-auto" onClick={retry} disabled={verifying || askingLibrary || settling}>
                <RotateCcw />
                {i.reinstall}
              </Button>
            )}
            {typeof game === "string" ? (
              <Button
                variant="primary"
                onClick={() => {
                  onClose();
                  useUiStore.getState().openGame(game);
                }}
              >
                <LibraryBig />
                {t.torrent.auto.actions.openGame}
              </Button>
            ) : askingLibrary ? (
              <Button variant="primary" disabled>
                <VantaLoader size={16} tone="mono" />
                {i.library.asking}
              </Button>
            ) : (
              <Button variant="primary" onClick={addToLibrary} disabled={empty || verifying}>
                <LibraryBig />
                {i.addToLibrary}
              </Button>
            )}
          </>
        ) : (
          <>
            <Button variant="ghost" className="mr-auto" onClick={onClose}>
              {t.common.close}
            </Button>
            {wizard === "offered" ? wizardButton : null}
            {elsewhere ? (
              <Button onClick={pickFolder}>
                <LibraryBig />
                {t.torrent.auto.pick}
              </Button>
            ) : null}
            <Button variant={wizard === "recommended" ? "secondary" : "primary"} onClick={retry} disabled={busy}>
              <RotateCcw />
              {i.reinstall}
            </Button>
            {wizard === "recommended" ? wizardButton : null}
          </>
        )}
      </DialogFooter>
    </>
  );
}

/** What becomes of the downloaded files that were to go after the install. */
function SetupFateRow({ completedId, fate, freed }: { completedId: number; fate: SetupFate; freed: number | null }) {
  const i = useT().torrent.install;
  const progress = useTorrents((s) => (fate === "checking" && s.verify?.completedId === completedId ? s.verify : null));
  const ratio = progress && progress.bytesTotal > 0 ? progress.bytesDone / progress.bytesTotal : null;
  const settling = fate === "waiting" || fate === "checking";
  const kept = !settling && fate !== "deleted";
  return (
    <div role="status" className="rounded-xl border border-card-border px-4 py-3">
      <p className={cn("flex items-start gap-2 text-[12px] leading-relaxed", kept ? "text-warning" : "text-muted-foreground")}>
        <span className="mt-[2px] shrink-0" aria-hidden>
          {settling ? <VantaLoader size={14} /> : kept ? <CircleAlert className="size-3.5" /> : <CircleCheck className="size-3.5 text-foreground" />}
        </span>
        <span className="tabular-nums min-w-0">{fate === "deleted" ? i.fate.deleted(formatSize(freed ?? 0)) : i.fate[fate]}</span>
      </p>
      {fate === "checking" ? <ProgressBar className="mt-3" label={i.verifying} value={ratio} state="neutral" /> : null}
    </div>
  );
}

/** One thing the run left behind, and what can be done with it. */
function ActionRow({ title, value, children }: { title: string; value: string | null; children: ReactNode }) {
  return (
    <div className="flex items-center gap-2 rounded-xl border border-card-border px-4 py-3">
      <p className="min-w-0 flex-1 truncate text-[13px] font-medium text-foreground">
        {title}
        {value !== null ? (
          <span className="font-normal text-muted-foreground">
            <Dot />
            <span className="numeric">{value}</span>
          </span>
        ) : null}
      </p>
      {children}
    </div>
  );
}

/** The step before an unfinished install's folder is deleted: which one, and how much is in it. */
function PartialQuestion({ partial, maybeFinished }: { partial: PartialInstall; maybeFinished: boolean }) {
  const e = useT().torrent.install.engine;
  return (
    <div role="alert" className="rounded-xl border border-warning/40 bg-warning/10 px-5 py-4">
      <p className="text-[15px] font-medium text-foreground">{e.partialTitle}</p>
      <p className="numeric mt-2 text-[13px] leading-relaxed break-all text-foreground select-text">{partial.target}</p>
      <p className="tabular-nums mt-1 text-[13px] text-muted-foreground"><Rich text={e.partialContents(partial.files, "{size}")} values={{ size: <span className="numeric">{formatSize(partial.bytes)}</span> }} /></p>
      <p className="mt-2.5 text-[13px] leading-relaxed text-foreground">{e.partialWarning}</p>
      {maybeFinished ? (
        <p className="mt-2 flex items-start gap-1.5 text-[13px] leading-relaxed text-warning">
          <CircleAlert className="mt-[3px] size-3.5 shrink-0" aria-hidden />
          {e.partialUncertain}
        </p>
      ) : null}
    </div>
  );
}

/** What the installer's uninstall record says about redistributables. */
function ComponentLine({ audit }: { audit: ComponentAudit }) {
  const i = useT().torrent.install;
  if (audit.redistSelected.length > 0) {
    return (
      <p className="mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-warning">
        <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
        <span>
          <Rich text={i.redistSelected} values={{ names: <span className="tabular-nums">{audit.redistSelected.join(", ")}</span> }} />
        </span>
      </p>
    );
  }
  if (audit.deselected.length === 0 && audit.selected.length === 0) return null;
  return (
    <p className="mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-muted-foreground">
      <CircleCheck className="mt-px size-3.5 shrink-0 text-foreground" aria-hidden />
      <span>
        {i.noRedist}
        {audit.deselected.length > 0 ? (
          <>
            {" "}
            <Rich text={i.skipped} values={{ names: <span className="tabular-nums text-foreground">{audit.deselected.join(", ")}</span> }} />
          </>
        ) : null}
      </span>
    </p>
  );
}
