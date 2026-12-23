/** While it installs: one percentage, the steps, and leaving it to run. */
import { Check, CircleAlert, CircleStop, FileCheck, Minimize2 } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { notify } from "@/app/notices";
import { formatEta, formatSize, receiveInstall, useTorrents } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { DialogBody, DialogFooter } from "@/components/ui/dialog";
import { ProgressBar } from "@/components/ui/progress-bar";
import { getT, useT } from "@/i18n";
import { formatPercent, formatSpeed } from "@/lib/format";
import { type CompletedDownload, errorMessage, type InstallProgress, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { everyWhileVisible } from "@/lib/visible-interval";
import { Disclosure } from "./InstallBits";
import { OwnSteps } from "./InstallSetup";
import { shownRatio, type Step, stepsOf } from "./install-view";

/** `step` `null`: in line, or Windows is asking. */
export function RunView({ item, install, step, onClose }: { item: CompletedDownload; install: InstallProgress | null; step: Step | null; onClose: () => void }) {
  const t = useT();
  const { run: r, engine: e } = t.torrent.install;
  const says = t.torrent.auto.sentence;
  const chain = item.autoInstall;
  const verified = useTorrents((s) => (step === "verify" && s.verify?.completedId === item.id && s.verify.bytesTotal > 0 ? s.verify.bytesDone / s.verify.bytesTotal : 0));
  const [asking, setAsking] = useState(false);
  const running = install?.phase === "running" ? install : null;
  const stopping = running?.cancelRequested ?? false;
  const ratio = step === null ? 0 : shownRatio(step, install?.percent ?? null);
  const steps = stepsOf(chain, install);
  const at = step === null ? -1 : steps.indexOf(step);

  const now = (() => {
    if (stopping) return r.stopping;
    switch (step) {
      case "install":
        return running === null || running.etaSecs === null ? r.etaUnknown : t.torrent.eta.left(formatEta(running.etaSecs));
      case "verify":
        return r.checking(formatPercent(verified));
      case "library":
        return says.library;
      case "clean":
        return says.cleaning;
      default:
        return chain?.stage === "permission" ? says.permission : chain?.stage === "waitingGame" ? says.waitingGame(chain.waitingFor) : says.queued(chain?.waitingFor ?? null);
    }
  })();

  // The time left and the percentage change all the while: they are not read out each time.
  const ticks = !stopping && (step === "install" || step === "verify");

  const cancel = () => {
    setAsking(false);
    void ipc.torrents.installCancel(item.id).then(receiveInstall, (err: unknown) => notify({ tone: "error", title: getT().torrent.install.engine.cancelFailed, message: errorMessage(err) }));
  };

  return (
    <>
      <DialogBody>
        <div className="flex items-baseline justify-between gap-4">
          {step !== null ? <p className="numeric text-[28px] leading-none font-medium text-foreground">{ratio === null ? "\u00a0" : formatPercent(ratio)}</p> : null}
          <p className={cn("min-w-0 text-[13px] text-foreground tabular-nums", step === null ? "flex min-h-7 items-end" : "text-right")} role={ticks ? undefined : "status"}>
            {now}
          </p>
        </div>
        <ProgressBar className="mt-4" label={e.progressOf(item.suggestedName)} value={ratio} state={stopping || step === null ? "muted" : "normal"} work="install" />
        <ol className="mt-4 flex flex-wrap items-center gap-x-2.5 gap-y-1.5 text-[12px]" aria-label={t.torrent.auto.stepsLabel}>
          {steps.map((key, i) => (
            <li key={key} aria-current={i === at ? "step" : undefined} className="flex items-center gap-2.5">
              {i > 0 ? <span aria-hidden className={cn("h-px w-3", i <= at ? "bg-hairline-strong" : "bg-hairline")} /> : null}
              <span className={cn("inline-flex items-center gap-1.5", i === at ? "text-foreground" : "text-muted-foreground")}>
                {i < at ? <span className="sr-only">{r.doneStep}</span> : null}
                <span className="grid size-3.5 shrink-0 place-items-center" aria-hidden>
                  {i < at ? <Check className="size-3.5" /> : i === at ? <VantaLoader size={14} /> : <span className="size-1.5 rounded-full border border-current" />}
                </span>
                {r.steps[key]}
              </span>
            </li>
          ))}
        </ol>
        {install !== null && step !== null ? (
          <Disclosure label={r.details} className="mt-5 border-t border-hairline pt-3">
            <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-6 gap-y-1.5 pl-7 text-[12px]">
              <Detail term={r.folder}>{install.target}</Detail>
              <Detail term={r.unpacked}>{formatSize(install.writtenBytes)}</Detail>
              <Detail term={r.speed}>{running === null || running.bytesPerSec === null ? "—" : formatSpeed(running.bytesPerSec)}</Detail>
              <Detail term={r.file}>{running?.step?.file ? `${running.step.file} · ${running.step.index}/${running.step.total}` : "—"}</Detail>
            </dl>
          </Disclosure>
        ) : null}
      </DialogBody>
      <DialogFooter>
        {/* An hour of work is not thrown away by one press: the question takes the note's place, "Vazgeç" the first press's. */}
        {asking && running !== null && !stopping ? (
          <>
            <p role="alert" className="mr-auto min-w-0 text-[12px] leading-snug text-foreground">
              {r.stopAsk}
            </p>
            <Button variant="ghost" autoFocus onClick={() => setAsking(false)}>
              {t.common.cancel}
            </Button>
            <Button variant="danger" onClick={cancel}>
              <CircleStop />
              {r.stopNow}
            </Button>
          </>
        ) : (
          <>
            <p className="mr-auto min-w-0 text-[12px] leading-snug text-muted-foreground">{stopping ? r.stoppingHint : r.leave}</p>
            {/* The later steps are short and are not called off. */}
            {running !== null ? (
              <Button variant="ghost" onClick={() => setAsking(true)} disabled={stopping}>
                <CircleStop />
                {r.stop}
              </Button>
            ) : null}
            <Button onClick={onClose}>
              <Minimize2 />
              {r.background}
            </Button>
          </>
        )}
      </DialogFooter>
    </>
  );
}

function Detail({ term, children }: { term: string; children: string }) {
  return (
    <>
      <dt className="text-muted-foreground">{term}</dt>
      <dd className="numeric truncate text-foreground select-text" title={children}>
        {children}
      </dd>
    </>
  );
}

/** After this long the user may stop following a setup window ("Takibi bırak"). */
const DISMISS_AFTER_SECS = 10;

/** The game's own setup window is open: what to do there, and the way out when it is no longer followed. */
export function OwnOpenView({ item, install, setup, onClose }: { item: CompletedDownload; install: InstallProgress; /** The installer that was started; `null` = the first. */ setup: string | null; onClose: () => void }) {
  const t = useT().torrent.install;
  const o = t.own;
  // Its own clock: the way out appears even if no news arrives any more.
  const [now, setNow] = useState(() => Date.now());
  const [dismissing, setDismissing] = useState(false);
  useEffect(() => everyWhileVisible(() => setNow(Date.now()), 1000), []);
  const mayDismiss = now / 1000 - install.startedAt >= DISMISS_AFTER_SECS;

  const dismiss = async () => {
    setDismissing(true);
    try {
      receiveInstall(await ipc.torrents.installDismiss(install.completedId));
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.install.own.dismissFailed, message: errorMessage(e) });
      setDismissing(false);
    }
  };

  return (
    <>
      <DialogBody className="space-y-5">
        <div className="flex items-center gap-4">
          <VantaLoader size={36} />
          <div className="min-w-0">
            <p className="text-[15px] font-medium text-foreground">{o.openTitle}</p>
            <p className="mt-1 text-[13px] leading-relaxed text-muted-foreground">
              {o.openBody} {o.lost}
            </p>
          </div>
        </div>
        <div className="border-t border-hairline pt-5">
          <OwnSteps setup={item.setups.find((s) => s.relativePath === setup) ?? item.setups[0]} repack={item.kind === "repack"} folder={install.target} />
        </div>
        {install.redistRunning ? <Aside icon={<CircleAlert />}>{o.redist}</Aside> : null}
        {install.fileCheckOpen ? <Aside icon={<FileCheck />}>{o.fileCheck}</Aside> : null}
      </DialogBody>
      <DialogFooter>
        <Button variant="ghost" className="mr-auto -ml-3.5" onClick={() => void dismiss()} disabled={!mayDismiss || dismissing} title={o.dismissHint}>
          {o.dismiss}
        </Button>
        <Button onClick={onClose}>
          <Minimize2 />
          {t.run.background}
        </Button>
      </DialogFooter>
    </>
  );
}

function Aside({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <p role="status" className="flex items-start gap-3 text-[13px] leading-relaxed text-muted-foreground [&_svg]:mt-0.5 [&_svg]:size-4 [&_svg]:shrink-0">
      {icon}
      {children}
    </p>
  );
}
