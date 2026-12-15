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
import { type ReactNode, useEffect, useState } from "react";
import { requestScan } from "@/app/library";
import { notify } from "@/app/notices";
import { formatSize, receiveInstall, useTorrents } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Field, Input } from "@/components/ui/input";
import { ScanBeam } from "@/components/ui/scan-beam";
import { getT, type Messages, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import {
  type CompletedDownload,
  type ComponentAudit,
  dialogs,
  errorMessage,
  type InstallProgress,
  type InstallTarget,
  IpcCallError,
  ipc,
  type SetupInfo,
  type VerifyReport,
} from "@/lib/tauri";
import { cn } from "@/lib/utils";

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
  if (install?.phase === "running") return <RunningView install={install} onClose={onClose} />;
  if (install) return <FinishedView item={item} install={install} onClose={onClose} />;
  return <SetupView item={item} setup={setup} onClose={onClose} />;
}

// ── Before: folder, wizard checklist, optional MD5 check ──────────────────────────────

type TargetCheck = { state: "idle" } | { state: "checking" } | { state: "ok"; target: InstallTarget } | { state: "error"; message: string };

const joinPath = (base: string, name: string) => `${base.replace(/[\\/]+$/, "")}\\${name}`;

function SetupView({ item, setup, onClose }: { item: CompletedDownload; setup: SetupInfo; onClose: () => void }) {
  const t = useT();
  const i = t.torrent.install;
  const [target, setTarget] = useState("");
  const [check, setCheck] = useState<TargetCheck>({ state: "idle" });
  const [report, setReport] = useState<VerifyReport | null>(null);
  const [verifying, setVerifying] = useState(false);
  const [starting, setStarting] = useState(false);

  // Default: the library folder scanned last, plus a clean game name.
  useEffect(() => {
    let gone = false;
    ipc.library
      .scanRoots()
      .then((roots) => {
        const latest = [...roots].sort((a, b) => b.addedAt - a.addedAt)[0];
        if (!gone && latest) setTarget((t) => (t === "" ? joinPath(latest.path, setup.suggestedName) : t));
      })
      .catch(() => {});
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
      // Through the same ordering as the events: a run that already ended
      // (a fast cancel) is never put back to "running" by this late reply.
      receiveInstall(await ipc.torrents.installStart(item.id, check.target.path, { engine: "wizard" }));
    } catch (e) {
      if (e instanceof IpcCallError && e.kind === "elevationCancelled") {
        notify({ tone: "info", title: getT().torrent.install.elevationDenied, message: getT().torrent.install.elevationDeniedHint });
      } else {
        notify({ tone: "error", title: getT().torrent.install.startFailed, message: errorMessage(e) });
      }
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

        <WizardChecklist />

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
        <Button variant="primary" onClick={() => void start()} disabled={check.state !== "ok" || starting || verifying}>
          {starting ? <VantaLoader size={16} tone="mono" /> : <PackageOpen />}
          {badReport ? i.installAnyway : i.start}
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
    <div className="relative rounded-xl border border-card-border px-4 py-3.5">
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
      {verifying && progress ? (
        <p className="numeric mt-3 flex min-w-0 items-center gap-3 text-[12px] text-muted-foreground">
          <span className="shrink-0 text-foreground">{t.common.percent(Math.floor(ratio * 100))}</span>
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
        <div className="relative rounded-xl border border-card-border px-5 py-4">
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

/** Inno Setup's documented exit codes, for a failed run. */
function failureText(i: Messages["torrent"]["install"], code: number | null): string {
  switch (code) {
    case 1:
    case 3:
    case 4:
    case 7:
      return i.failure[code];
    case 8:
      return i.failure[7];
    default:
      return i.failure.other;
  }
}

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
  const installed = phase === "completed" || phase === "uncertain";
  const empty = install.writtenBytes === 0;

  const addToLibrary = () => {
    onClose();
    requestScan(install.target);
  };

  const verify = async () => {
    if (verifying) return;
    setVerifying(true);
    setReport(null);
    try {
      setReport(await ipc.torrents.verifyInstalled(item.id));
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

  return (
    <>
      <DialogBody className="space-y-4">
        <div className="rounded-xl border border-card-border px-5 py-4">
          <p className="flex items-center gap-2 text-[14px] font-medium text-foreground">
            {phase === "completed" ? <CircleCheck className="size-4 shrink-0 text-brand" aria-hidden /> : null}
            {phase === "failed" ? <CircleAlert className="size-4 shrink-0 text-destructive" aria-hidden /> : null}
            {install.dismissed ? i.dismissedTitle : i.titles[phase]}
            {install.exitCode !== null && phase !== "completed" ? (
              <span className="numeric ml-auto text-[12px] font-normal text-faint">{i.exitCode(install.exitCode)}</span>
            ) : null}
          </p>
          <p className="numeric mt-1 truncate text-[12px] text-muted-foreground select-text" title={install.target}>
            {i.writtenTo(formatSize(install.writtenBytes), install.target)}
          </p>
          {phase === "cancelled" ? (
            <p className="mt-2 text-[12px] leading-relaxed text-muted-foreground">
              {cancelText(i, install.exitCode)}
              {!empty ? i.leftovers : ""}
            </p>
          ) : null}
          {phase === "failed" ? (
            <p className="mt-2 text-[12px] leading-relaxed text-warning">
              {failureText(i, install.exitCode)}
              {i.failedHint}
            </p>
          ) : null}
          {phase === "uncertain" ? (
            <p className="mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-warning">
              <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
              {install.dismissed ? i.dismissedHint : i.uncertainHint}
            </p>
          ) : null}
          {phase === "completed" ? (
            <p className="mt-2 text-[12px] text-muted-foreground">{i.completedHint}</p>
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
      </DialogBody>
      <DialogFooter className="flex-wrap justify-end">
        {confirmClean ? (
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
            <Button onClick={() => void ipc.torrents.openCompletedFolder(item.id).catch(() => {})} aria-label={i.openDownloadFolder} size="icon" title={i.openDownloadFolder}>
              <FolderOpen />
            </Button>
            <Button onClick={() => setConfirmClean(true)} disabled={!item.present || verifying}>
              <Trash2 />
              {i.clean(formatSize(item.totalBytes))}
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
            <Button variant="primary" onClick={retry}>
              <RotateCcw />
              {i.reinstall}
            </Button>
          </>
        )}
      </DialogFooter>
    </>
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
