import {
  CircleAlert,
  CircleCheck,
  FileCheck,
  FolderOpen,
  FolderSearch,
  LibraryBig,
  Link2Off,
  MemoryStick,
  PackageMinus,
  PackageOpen,
  RotateCcw,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { requestScan, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { formatSize, receiveInstall, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Field, Input } from "@/components/ui/input";
import { ProgressBar } from "@/components/ui/progress-bar";
import { ScanBeam } from "@/components/ui/scan-beam";
import { getT, type Messages, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import {
  type CompletedDownload,
  type ComponentAudit,
  dialogs,
  errorMessage,
  type InstallEngine,
  type InstallOptionsInput,
  type InstallPriority,
  type InstallProgress,
  type InstallTarget,
  IpcCallError,
  ipc,
  type PartialInstall,
  type ProbeReport,
  type SetupInfo,
  type VerifyReport,
} from "@/lib/tauri";
import { formatPercent } from "@/lib/format";
import { wizardFailure } from "@/lib/install-progress";
import { cn } from "@/lib/utils";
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
import {
  buildOptions,
  canCleanPartial,
  chooseEngine,
  DEFAULT_PRIORITY,
  defaultInstallRoot,
  endKind,
  fallbackReason,
  initialSelection,
  joinPath,
  type MemoryMode,
  parentFolder,
  type ProbeState,
  runButtons,
  toggleComponent,
  wizardStep,
} from "./install-options";

/**
 * The repack installer assistant. Nothing runs until "Kurulumu Başlat":
 * Rust finds the download's own `setup.exe` by id, checks the install
 * folder and builds the Inno Setup arguments itself. The repack's own
 * wizard stays visible: its component page is the one reliable place to
 * untick DirectX / Visual C++, and Vanta audits the result afterwards.
 */
export function InstallDialog({ item, onClose }: { item: CompletedDownload | null; onClose: () => void }) {
  const t = useT().torrent.install;
  const setup = item?.setup ?? null;
  return (
    <Dialog open={item !== null && setup !== null} onOpenChange={(open) => (open ? undefined : onClose())}>
      {item && setup ? (
        <DialogContent title={t.title} description={item.name} size="md">
          <InstallFlow key={item.id} item={item} setup={setup} onClose={onClose} />
        </DialogContent>
      ) : null}
    </Dialog>
  );
}

function InstallFlow({ item, setup, onClose }: { item: CompletedDownload; setup: SetupInfo; onClose: () => void }) {
  const install = useTorrents((s) => (s.install?.completedId === item.id ? s.install : null));
  if (install?.phase === "running")
    return install.engine === "arc" ? <EngineRunningView install={install} onClose={onClose} /> : <RunningView install={install} onClose={onClose} />;
  if (install) return <FinishedView item={item} install={install} onClose={onClose} />;
  return <SetupView item={item} setup={setup} onClose={onClose} />;
}

// ── Before: folder, wizard checklist, optional MD5 check ──────────────────────────────

type TargetCheck = { state: "idle" } | { state: "checking" } | { state: "ok"; target: InstallTarget } | { state: "error"; message: string };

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

function SetupView({ item, setup, onClose }: { item: CompletedDownload; setup: SetupInfo; onClose: () => void }) {
  const t = useT();
  const i = t.torrent.install;
  const [target, setTarget] = useState("");
  const [check, setCheck] = useState<TargetCheck>({ state: "idle" });
  const [report, setReport] = useState<VerifyReport | null>(null);
  const [verifying, setVerifying] = useState(false);
  const [starting, setStarting] = useState(false);
  const [probe, setProbe] = useState<ProbeState>({ state: "loading" });
  const [engineChoice, setEngineChoice] = useState<InstallEngine | null>(null);
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [memoryMode, setMemoryMode] = useState<MemoryMode>("auto");
  const [memoryGb, setMemoryGb] = useState(8);
  const [priority, setPriority] = useState<InstallPriority>(DEFAULT_PRIORITY);
  const navigate = useUiStore((s) => s.navigate);
  const probedFor = useRef<string | null>(null);

  // Default: the folder the last game went into (before any: the library's own), plus a clean game name.
  useEffect(() => {
    let gone = false;
    ipc.library
      .scanRoots()
      .catch(() => [])
      .then((roots) => {
        const games = (useLibrary.getState().games ?? []).map((g) => g.installDir);
        const installed = (useTorrents.getState().completed ?? []).flatMap((c) => (c.installed ? [c.installed.folder] : []));
        const root = defaultInstallRoot(useUiStore.getState().prefs.installRoot, roots, [...games, ...installed]);
        if (!gone && root !== null) setTarget((t) => (t === "" ? joinPath(root, setup.suggestedName) : t));
      });
    return () => {
      gone = true;
    };
  }, [setup.suggestedName]);

  // Rust checks every typed folder (after a short pause) and reads the drive's free space.
  useEffect(() => {
    const path = target.trim();
    if (path === "") {
      setCheck({ state: "idle" });
      return;
    }
    let gone = false;
    setCheck({ state: "checking" });
    const timer = window.setTimeout(() => {
      ipc.torrents
        .installTarget(path)
        .then((t) => !gone && setCheck({ state: "ok", target: t }))
        .catch((e: unknown) => !gone && setCheck({ state: "error", message: errorMessage(e) }));
    }, 300);
    return () => {
      gone = true;
      window.clearTimeout(timer);
    };
  }, [target]);

  // The probe is read-only and runs once for the first valid folder, held for
  // a moment so the skeleton does not flash.
  const validTarget = check.state === "ok" ? check.target.path : null;
  useEffect(() => {
    if (validTarget === null || probedFor.current !== null) return;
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
  }, [validTarget, item.id]);

  const engine: InstallEngine = engineChoice ?? chooseEngine(probe, item.engineFailed);
  const probeReport: ProbeReport | null = probe.state === "ready" ? probe.report : null;
  const fallback = fallbackReason(probe);

  const pick = async () => {
    const picked = await dialogs.pickFolder(i.pickFolder);
    if (!picked) return;
    const named = picked.replace(/[\\/]+$/, "").toLowerCase().endsWith(`\\${setup.suggestedName.toLowerCase()}`);
    setTarget(named ? picked : joinPath(picked, setup.suggestedName));
  };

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
      await startInstall(item.id, check.target.path, buildOptions(engine, probeReport, selected, { mode: memoryMode, limitGb: memoryGb }, priority));
    } finally {
      setStarting(false);
    }
  };

  const badReport = report !== null && (report.corrupt > 0 || report.missing > 0 || report.rejected > 0);

  return (
    <>
      <DialogBody className="space-y-5">
        <p className="flex min-w-0 items-center gap-2 text-[12px] text-muted-foreground">
          <PackageOpen className="size-4 shrink-0 text-brand" aria-hidden />
          <span className="numeric truncate select-text" title={setup.relativePath}>
            {setup.relativePath}
          </span>
          <span className="numeric ml-auto shrink-0 text-faint">{formatSize(item.totalBytes)}</span>
        </p>

        <div>
          <div className="flex items-end gap-2">
            <Field id="install-target" label={i.target} className="min-w-0 flex-1">
              <Input
                id="install-target"
                value={target}
                onChange={(e) => setTarget(e.target.value)}
                placeholder={i.targetPlaceholder}
                spellCheck={false}
                autoComplete="off"
                className="numeric"
              />
            </Field>
            <Button onClick={() => void pick()}>
              <FolderSearch />
              {i.pick}
            </Button>
          </div>
          <TargetLine check={check} need={item.totalBytes} />
        </div>

        {probe.state === "loading" && check.state === "ok" ? <ProbeSkeleton /> : null}
        {fallback !== null ? <FallbackStrip reason={fallback} /> : item.engineFailed && probeReport && engine === "wizard" ? <FallbackStrip reason="failedBefore" /> : null}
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
        {engine === "wizard" && probe.state !== "loading" ? <WizardChecklist /> : null}

        {setup.hasMd5 ? (
          <VerifySection
            completedId={item.id}
            title={i.verifyTitle}
            hint={i.verifyHint}
            verifying={verifying}
            report={report}
            onVerify={() => void verify()}
          />
        ) : (
          <p className="text-[12px] text-faint">{i.noMd5}</p>
        )}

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

/** What to do in the repack's own wizard; Vanta cannot untick these for you. */
function WizardChecklist() {
  const i = useT().torrent.install;
  return (
    <div className="rounded-xl border border-card-border px-4 py-3.5">
      <p className="text-[13px] font-medium text-foreground">{i.wizard}</p>
      <ul className="mt-2.5 space-y-2 text-[12px] leading-relaxed text-muted-foreground">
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
        <ChecklistRow icon={<Link2Off />}>
          <Rich text={i.shortcutsOff} values={{ switches: <span className="numeric">/NOICONS /TASKS=""</span> }} />
        </ChecklistRow>
        <ChecklistRow icon={<MemoryStick />}>{i.ramLimit}</ChecklistRow>
        <ChecklistRow icon={<FileCheck />}>{i.quickSfv}</ChecklistRow>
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

function TargetLine({ check, need }: { check: TargetCheck; need: number }) {
  const i = useT().torrent.install;
  if (check.state === "idle") return <p className="mt-2 text-[12px] text-faint">{i.targetIdle}</p>;
  if (check.state === "checking")
    return (
      <p className="mt-2 flex items-center gap-2 text-[12px] text-muted-foreground">
        <VantaLoader size={12} /> {i.checking}
      </p>
    );
  if (check.state === "error")
    return (
      <p className="mt-2 flex items-start gap-1.5 text-[12px] text-destructive">
        <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
        {check.message}
      </p>
    );
  const free = check.target.freeBytes;
  const tight = free !== null && free < need;
  return (
    <p className={cn("numeric mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-[12px]", tight ? "text-warning" : "text-muted-foreground")}>
      <span>{i.freeSpace(free === null ? i.unknown : formatSize(free))}</span>
      <span className="text-faint">{check.target.exists ? i.folderExists : i.folderNew}</span>
      {tight ? <span>{i.tight(formatSize(need))}</span> : null}
    </p>
  );
}

function VerifySection({
  completedId,
  title,
  hint,
  verifying,
  report,
  onVerify,
}: {
  completedId: number;
  title: string;
  hint: string;
  verifying: boolean;
  report: VerifyReport | null;
  onVerify: () => void;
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
        <Button size="sm" onClick={onVerify} disabled={verifying}>
          {verifying ? <VantaLoader size={14} value={ratio} /> : <ShieldCheck />}
          {verifying ? i.verifying : report ? i.reverify : i.verify}
        </Button>
      </div>
      {verifying ? <ProgressBar className="mt-3" label={title} value={progress ? ratio : null} state="neutral" /> : null}
      {verifying && progress ? (
        <p className="numeric mt-2 flex min-w-0 items-center gap-3 text-[12px] text-muted-foreground">
          <span className="shrink-0 text-foreground">{formatPercent(ratio)}</span>
          <span className="shrink-0">
            {i.filesProgress(progress.filesDone, progress.filesTotal, formatSize(progress.bytesDone), formatSize(progress.bytesTotal))}
          </span>
          <span className="min-w-0 truncate text-faint" title={progress.current}>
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
      <dl className="numeric flex flex-wrap gap-2 text-[12px]">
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
    <div
      className={cn(
        "inline-flex h-6 items-center gap-1.5 rounded-md border px-2",
        bad && value > 0 ? "border-warning/40 bg-warning/10 text-warning" : "border-card-border bg-elevated text-muted-foreground",
      )}
    >
      <dt className="font-sans">{label}</dt>
      <dd className="font-medium text-foreground">{value}</dd>
    </div>
  );
}

// ── While setup.exe runs ──────────────────────────────────────────────────

function Stat({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <p className="text-[12px] text-faint">{label}</p>
      <p className="numeric mt-1 truncate text-[15px] leading-none font-medium text-foreground">{children}</p>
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
            {buttons.cancelDisabled ? <VantaLoader size={16} tone="mono" /> : null}
            {buttons.cancelDisabled ? i.engine.stopping : i.engine.cancel}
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
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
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
              <p className="text-[14px] font-medium text-foreground">{i.wizardOpen}</p>
              <p className="mt-0.5 text-[12px] text-muted-foreground">{i.wizardOpenHint}</p>
            </div>
          </div>
          <div className="mt-4 grid grid-cols-3 gap-4">
            <Stat label={i.written}>{formatSize(install.writtenBytes)}</Stat>
            <Stat label={i.duration}>{elapsed(i, install.startedAt, now)}</Stat>
            <Stat label={i.process}>{install.elevated ? i.elevated : install.pid !== null ? `setup.exe · ${install.pid}` : "setup.exe"}</Stat>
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

function FinishedView({ item, install, onClose }: { item: CompletedDownload; install: InstallProgress; onClose: () => void }) {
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
  const canCheckDownload = phase === "failed" && kind !== "interrupted" && item.present && item.setup?.hasMd5 === true;
  const asking = partial !== null || confirmClean;

  const addToLibrary = () => {
    onClose();
    requestScan(install.target);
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
      const freed = await ipc.torrents.removeCompleted(item.id, true);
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
      if (!(await startInstall(item.id, install.target, { engine: "wizard" }))) setRetrying(false);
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
          <p className="flex items-center gap-2 text-[14px] font-medium text-foreground">
            {phase === "completed" ? <CircleCheck className="size-4 shrink-0 text-brand" aria-hidden /> : null}
            {phase === "failed" ? <CircleAlert className="size-4 shrink-0 text-destructive" aria-hidden /> : null}
            {install.dismissed ? i.dismissedTitle : kind === "interrupted" ? e.interruptedTitle : engineRun && phase === "uncertain" ? e.uncertainTitle : phase === "failed" && stuck ? e.unpackTitle : i.titles[phase]}
            {kind === "interrupted" ? (
              <span className="inline-flex h-[20px] items-center rounded-md border border-warning/40 bg-warning/10 px-1.5 text-[11px] font-medium text-warning">
                {e.interrupted}
              </span>
            ) : null}
            {install.exitCode !== null && phase !== "completed" && !engineRun ? (
              <span className="numeric ml-auto text-[12px] font-normal text-faint">{i.exitCode(install.exitCode)}</span>
            ) : null}
          </p>
          <p className="numeric mt-1 truncate text-[12px] text-muted-foreground select-text" title={install.target}>
            {i.writtenTo(formatSize(install.writtenBytes), install.target)}
          </p>
          {kind === "interrupted" ? (
            <p className="mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-warning">
              <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
              {e.interruptedHint}
            </p>
          ) : null}
          {kind !== "interrupted" && phase === "cancelled" ? (
            <p className="mt-2 text-[12px] leading-relaxed text-muted-foreground">
              {engineRun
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
          {phase === "completed" ? (
            <p className="mt-2 text-[12px] text-muted-foreground">{i.completedHint}</p>
          ) : null}
          {engineRun && install.report ? (
            <>
              {phase === "completed" ? (
                <p className="numeric mt-2 text-[12px] text-foreground">{e.completedSummary(install.report.filesOk, durationText(i, install.report.secs))}</p>
              ) : null}
              <EngineLog report={install.report} />
            </>
          ) : null}
          {installed && install.components ? <ComponentLine audit={install.components} /> : null}
        </div>
        {installed && install.hasInstalledManifest ? (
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
        {!asking && installed && item.present ? (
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
              text={i.cleanBody}
              values={{
                files: <span className="numeric">{item.fileCount}</span>,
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
            <Button variant="primary" onClick={() => void cleanPartial(partial.target)} disabled={cleaningPartial}>
              {cleaningPartial ? <VantaLoader size={16} tone="mono" /> : <Trash2 />}
              {e.yesCleanPartial}
            </Button>
          </>
        ) : confirmClean ? (
          <>
            <Button variant="ghost" onClick={() => setConfirmClean(false)} disabled={cleaning}>
              {t.common.back}
            </Button>
            <Button variant="primary" onClick={() => void clean()} disabled={cleaning}>
              {cleaning ? <VantaLoader size={16} tone="mono" /> : <Trash2 />}
              {i.yesClean}
            </Button>
          </>
        ) : installed ? (
          <>
            <Button variant="ghost" className="mr-auto" onClick={retry} disabled={verifying}>
              <RotateCcw />
              {i.reinstall}
            </Button>
            <Button variant="primary" onClick={addToLibrary} disabled={empty || verifying}>
              <LibraryBig />
              {i.addToLibrary}
            </Button>
          </>
        ) : (
          <>
            <Button variant="ghost" className="mr-auto" onClick={onClose}>
              {t.common.close}
            </Button>
            {wizard === "offered" ? wizardButton : null}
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

/** One thing the run left behind, and what can be done with it. */
function ActionRow({ title, value, children }: { title: string; value: string | null; children: ReactNode }) {
  return (
    <div className="flex items-center gap-2 rounded-xl border border-card-border px-4 py-3">
      <p className="min-w-0 flex-1 truncate text-[13px] font-medium text-foreground">
        {title}
        {value !== null ? <span className="numeric font-normal text-muted-foreground"> · {value}</span> : null}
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
      <p className="text-[14px] font-medium text-foreground">{e.partialTitle}</p>
      <p className="numeric mt-2 text-[13px] leading-relaxed break-all text-foreground select-text">{partial.target}</p>
      <p className="numeric mt-1 text-[13px] text-muted-foreground">{e.partialContents(partial.files, formatSize(partial.bytes))}</p>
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
          <Rich text={i.redistSelected} values={{ names: <span className="numeric">{audit.redistSelected.join(", ")}</span> }} />
        </span>
      </p>
    );
  }
  if (audit.deselected.length === 0 && audit.selected.length === 0) return null;
  return (
    <p className="mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-muted-foreground">
      <CircleCheck className="mt-px size-3.5 shrink-0 text-brand" aria-hidden />
      <span>
        {i.noRedist}
        {audit.deselected.length > 0 ? (
          <>
            {" "}
            <Rich text={i.skipped} values={{ names: <span className="numeric text-foreground">{audit.deselected.join(", ")}</span> }} />
          </>
        ) : null}
      </span>
    </p>
  );
}
