/**
 * "Kur ve unut" (Step 16.17) on screen: the choice in the download
 * confirmation, the mark on a running download, its on/off button, and the
 * chain on a finished download's card. Rust runs the chain; what each stage
 * looks like is decided in `auto-install-view.ts`.
 */
import { Check, CircleAlert, CircleCheck, Disc3, Eye, Film, FolderInput, HardDrive, Hourglass, ListChecks, PackageCheck, PackageOpen, RotateCcw, ShieldCheck, TriangleAlert, X } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { notify } from "@/app/notices";
import { formatEta, formatSize, retryAutoInstall, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { ProgressBar } from "@/components/ui/progress-bar";
import { Switch } from "@/components/ui/switch";
import { useT } from "@/i18n";
import { Dot, Dotted, Rich } from "@/i18n/rich";
import { formatPercent, plainSize } from "@/lib/format";
import { type AutoInstallView, dialogs, errorMessage, type FilmContent, type InstallPlan, type InstallTarget, ipc, type TorrentRow } from "@/lib/tauri";
import { installBarState, installRatio, neverLoaded } from "@/lib/torrent-summary";
import { revealSoon } from "@/lib/reveal";
import { cn } from "@/lib/utils";
import { type ChainAction, chainActions, chainSentence, chainSteps, chainTone, type DownloadFiles, isChainBusy, planEffects } from "./auto-install-view";
import { CardFoot, FILLED } from "./CardFoot";
import { joinPath } from "./install-options";
import { proposedInstallRoot } from "./InstallTarget";
import { driveOf } from "./space-check";
import { type FolderAnswer, useFolderAnswer } from "./use-folder-answer";

const fail = (title: string) => (e: unknown) => notify({ tone: "error", title, message: errorMessage(e) });

// ── Confirm dialog ────────────────────────────────────────────────────────

export interface AutoInstallChoice {
  on: boolean;
  /** `null` while read, and when there is none to propose. */
  root: string | null;
  reading: boolean;
  /** Nobody chose `root`: Vanta proposes a folder that is not there yet. */
  suggested: boolean;
  /** What Rust says of a game's folder in `root`; `null` until its answer. */
  check: FolderAnswer<InstallTarget> | null;
  wipeSetup: boolean;
  sleepAfter: boolean;
  shortcut: boolean;
  /** What `torrent_add` gets; `null` = off. */
  plan: InstallPlan | null;
  /** On, but the folder is not accepted (yet): the download waits for it. */
  blocked: boolean;
  setOn: (on: boolean) => void;
  setWipeSetup: (on: boolean) => void;
  setSleepAfter: (on: boolean) => void;
  setShortcut: (on: boolean) => void;
  pick: () => Promise<void>;
}

const checkTarget = (folder: string) => ipc.torrents.installTarget(folder);

/**
 * The switch and its boxes remember the last choice. The folder is the one
 * installs propose; while none is known, one for games on the drive the
 * download (`destination`) goes to.
 */
export function useAutoInstallChoice(destination: string): AutoInstallChoice {
  const t = useT().torrent.auto;
  const prefs = useUiStore((s) => s.prefs.autoInstall);
  const setPrefs = useUiStore((s) => s.setAutoInstall);
  const [known, setKnown] = useState<{ root: string | null } | null>(null);
  const drive = driveOf(destination);
  const suggested = known !== null && known.root === null && drive !== null;
  const proposed = suggested ? `${drive}\\${t.gamesFolder}` : (known?.root ?? null);
  const { on, wipeSetup, sleepAfter, shortcut } = prefs;

  useEffect(() => {
    let gone = false;
    void proposedInstallRoot().then((proposed) => !gone && setKnown((k) => k ?? { root: proposed }));
    return () => {
      gone = true;
    };
  }, []);

  // Rust checks the folder again when the download is added; asked here first, a refusal does not use up the preview.
  // Asked before the switch is on too: then its options open with the answer in them.
  // Rust checks the game's own folder (root + its name), so a drive root is fine: a stand-in name is checked here.
  const game = proposed === null ? undefined : joinPath(proposed, "Vanta");
  const answer = useFolderAnswer(game, checkTarget);
  // Where Vanta's own suggestion cannot be used the user picks, without an error about a folder they never chose.
  const unusable = suggested && answer !== null && answer.folder === game && answer.value === null;
  const [root, check] = unusable ? [null, null] : [proposed, answer];

  const pick = async () => {
    const picked = await dialogs.pickFolder(t.pickTitle);
    if (picked) setKnown({ root: picked });
  };

  return {
    on,
    root,
    reading: known === null,
    suggested,
    check,
    wipeSetup,
    sleepAfter,
    shortcut,
    plan: on && root !== null ? { installRoot: root, wipeSetup, sleepAfter, shortcut } : null,
    blocked: on && (root === null || check === null || check.folder !== game || check.value === null),
    setOn: (value) => setPrefs({ on: value }),
    setWipeSetup: (value) => setPrefs({ wipeSetup: value }),
    setSleepAfter: (value) => setPrefs({ sleepAfter: value }),
    setShortcut: (value) => setPrefs({ shortcut: value }),
    pick,
  };
}

function Option({ checked, onChange, disabled, hint, value, children }: { checked: boolean; onChange: (on: boolean) => void; disabled: boolean; hint: string; value?: string | null; children: ReactNode }) {
  return (
    <label className="flex cursor-pointer items-center gap-3 text-[13px] text-foreground" title={hint}>
      <input type="checkbox" className="size-4 shrink-0 accent-brand" checked={checked} onChange={() => onChange(!checked)} disabled={disabled} />
      <span className="min-w-0 flex-1">{children}</span>
      {value ? <span className="numeric shrink-0 text-[12px] text-muted-foreground">{value}</span> : null}
    </label>
  );
}

/**
 * Design A: a switch in the dialog's body; its options open under it. Without
 * a repack in the download (`installer`), or with a film (`content`), there is
 * nothing to switch on: it says what comes next instead, in the same room.
 */
export function AutoInstallSection({
  choice,
  content,
  installer,
  setupBytes,
  tight,
  disabled,
}: {
  choice: AutoInstallChoice;
  content: FilmContent | null;
  installer: "repack" | "own" | null;
  /** `null` until the file list is there. */
  setupBytes: number | null;
  /** The game may not fit where it goes. */
  tight: boolean;
  disabled: boolean;
}) {
  const t = useT();
  const a = t.torrent.auto;
  const options = useRef<HTMLDivElement>(null);
  const turn = (on: boolean) => {
    choice.setOn(on);
    if (on) revealSoon(options);
  };
  const wanted = content === null && installer === "repack";
  const [title, intro, Icon] =
    content === "video"
      ? [a.watchable, a.watchableHint, Film]
      : content === "disc"
        ? [a.disc, a.discHint, Disc3]
        : installer === "repack"
          ? [a.title, a.intro, PackageCheck]
          : installer === "own"
            ? [a.ownWindow, a.ownWindowHint, PackageOpen]
            : [a.noSetup, a.noSetupHint, PackageOpen];
  return (
    <div className="mt-4 border-t border-hairline pt-4">
      <div className="flex items-start gap-3">
        <Icon className={cn("mt-px size-4 shrink-0", wanted && choice.on ? "text-brand" : "text-muted-foreground")} aria-hidden />
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-medium text-foreground">{title}</p>
          <p className="mt-0.5 min-h-[2lh] text-[12px] leading-relaxed text-muted-foreground">{intro}</p>
        </div>
        {wanted ? <Switch className="mt-0.5 ml-1" checked={choice.on} onCheckedChange={turn} disabled={disabled} aria-label={a.title} /> : null}
      </div>
      {/* Only while it is on: the options come in (opacity, transform), the dialog grows smoothly (`DialogContent resizes`) or its body scrolls to them. */}
      {wanted && choice.on && !choice.reading ? (
        <div ref={options} className="reveal-in mt-3 flex flex-col gap-2.5 rounded-xl border border-hairline bg-canvas px-4 py-3">
          <div className="flex items-center gap-3">
            {choice.root !== null ? (
              <>
                <span className="shrink-0 text-[12px] text-faint">{a.where}</span>
                <span className="flex min-w-0 flex-1 items-center gap-2 text-[13px] text-foreground" title={`${choice.root}\n${choice.suggested ? a.suggestedHint : a.whereHint}`}>
                  <span className="min-w-0 truncate">
                    <span className="numeric select-text">{choice.root}</span>
                    <span className="text-faint"> {a.withName}</span>
                  </span>
                  {choice.suggested ? <Badge size="sm">{a.suggested}</Badge> : null}
                </span>
              </>
            ) : (
              <span className="min-w-0 flex-1 text-[13px] text-foreground">{a.pickTitle}</span>
            )}
            <Button size="sm" variant={choice.root !== null ? "ghost" : "secondary"} className="-mr-2" onClick={() => void choice.pick()} disabled={disabled}>
              <FolderInput />
              {choice.root !== null ? t.common.change : a.pick}
            </Button>
          </div>
          {choice.check?.error ? (
            <p role="alert" className="-mt-1 flex items-start gap-1.5 text-[12px] leading-relaxed text-destructive">
              <CircleAlert className="mt-[3px] size-3.5 shrink-0" aria-hidden />
              {errorMessage(choice.check.error)}
            </p>
          ) : tight ? (
            <p role="status" className="-mt-1 flex items-start gap-1.5 text-[12px] leading-relaxed text-warning">
              <TriangleAlert className="mt-[3px] size-3.5 shrink-0" aria-hidden />
              {a.tight}
            </p>
          ) : null}
          <Option checked={choice.wipeSetup} onChange={choice.setWipeSetup} disabled={disabled} hint={a.effectHint.wipe} value={setupBytes === null ? null : formatSize(setupBytes)}>
            {a.wipe}
          </Option>
          <Option checked={choice.shortcut} onChange={choice.setShortcut} disabled={disabled} hint={a.shortcutHint}>
            {a.shortcut}
          </Option>
          <Option checked={choice.sleepAfter} onChange={choice.setSleepAfter} disabled={disabled} hint={a.effectHint.sleep}>
            {a.sleep}
          </Option>
        </div>
      ) : null}
    </div>
  );
}

// ── Running download ──────────────────────────────────────────────────────

/** What happens after the install stands before the folder: a narrow card cuts the end of the line, the tooltip has it all. */
export function PlanMark({ plan, className }: { plan: NonNullable<TorrentRow["installPlan"]>; className?: string }) {
  const a = useT().torrent.auto;
  const effects = planEffects(plan);
  return (
    <p
      className={cn("flex min-w-0 items-center gap-1.5 text-[12px] text-muted-foreground", className)}
      title={[plan.target, ...effects.map((effect) => a.effectHint[effect])].join("\n")}
    >
      <PackageCheck className="size-3.5 shrink-0 text-brand" aria-hidden />
      <span className="shrink-0">{a.planned}</span>
      <span className="min-w-0 truncate text-faint">
        {"· "}
        {effects.map((effect) => `${a.effect[effect]} · `)}
        <span className="numeric">{plan.target}</span>
      </span>
    </p>
  );
}

/** Turns "Bitince kur" on (with the remembered boxes and the proposed folder) or off while a download runs. */
export function PlanToggle({ row }: { row: TorrentRow }) {
  const a = useT().torrent.auto;
  const prefs = useUiStore((s) => s.prefs.autoInstall);
  const [busy, setBusy] = useState(false);
  const planned = row.installPlan !== null;
  // A finished one has already passed the moment a plan acts on.
  const finished = row.status === "seeding" || row.status === "completed";
  const label = planned ? a.turnOff : a.turnOn;
  // Turned on here, no box is shown: the tooltip says what the remembered ones do.
  const hint = planned ? label : [label, ...planEffects(prefs).map((effect) => a.effectHint[effect])].join("\n");

  const toggle = async () => {
    setBusy(true);
    try {
      if (planned) {
        await ipc.torrents.setInstallPlan(row.id, null);
        return;
      }
      const root = (await proposedInstallRoot()) ?? (await dialogs.pickFolder(a.pickTitle));
      if (!root) return;
      const { wipeSetup, sleepAfter, shortcut } = prefs;
      await ipc.torrents.setInstallPlan(row.id, { installRoot: root, wipeSetup, sleepAfter, shortcut });
    } catch (e) {
      fail(a.planFailed)(e);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Button
      size="icon"
      variant="ghost"
      aria-label={label}
      title={hint}
      aria-pressed={planned}
      disabled={busy || finished || neverLoaded(row)}
      className={cn(planned && "text-brand hover:text-brand")}
      onClick={() => void toggle()}
    >
      {busy ? <VantaLoader size={14} /> : <PackageCheck />}
    </Button>
  );
}

// ── Finished download: the chain ──────────────────────────────────────────

/** The card's badge while a chain is on it. */
export function ChainBadge({ chain }: { chain: AutoInstallView }) {
  const a = useT().torrent.auto;
  return (
    <>
      {isChainBusy(chain.stage) ? <VantaLoader size={14} /> : chain.stage === "done" ? <CircleCheck aria-hidden /> : null}
      {a.badge[chain.stage]}
    </>
  );
}

function Steps({ chain, fits }: { chain: AutoInstallView; fits: boolean }) {
  const a = useT().torrent.auto;
  // Room was made: the step only waits for "Yeniden dene".
  const steps = chainSteps(chain).map((step) => (fits && step.state === "stop" ? { ...step, state: "wait" as const } : step));
  return (
    <ol className="mt-3 flex min-w-0 flex-wrap items-center gap-1.5 text-[12px]" aria-label={a.stepsLabel}>
      {steps.map(({ key, state }, i) => (
        <li key={key} className="flex min-w-0 items-center gap-1.5">
          {i > 0 ? (
            <span aria-hidden className={cn("h-px w-3 shrink-0", state === "done" || steps[i - 1]?.state === "done" ? "bg-brand/50" : "bg-hairline")} />
          ) : null}
          <span
            className={cn(
              "inline-flex items-center gap-1 whitespace-nowrap",
              state === "done" && "text-muted-foreground",
              state === "now" && "font-medium text-foreground",
              state === "wait" && "text-faint",
              state === "stop" && "font-medium text-warning",
            )}
          >
            {state === "done" ? (
              <Check className="size-3.5 text-brand" aria-hidden />
            ) : state === "now" ? (
              <VantaLoader size={12} />
            ) : (
              // The sentence below has the warning sign: one is enough.
              <span aria-hidden className={cn("mx-[3px] size-1.5 rounded-full bg-current", state === "wait" && "opacity-60")} />
            )}
            {a.steps[key]}
          </span>
        </li>
      ))}
    </ol>
  );
}

interface RoomNow {
  freeBytes: number | null;
  /** The game that did not fit does by now. */
  fits: boolean;
}

/** A chain stopped by a full drive looks at the drive again whenever the window comes back: the user went to make room. */
function useRoomNow(chain: AutoInstallView): RoomNow {
  const needed = chain.stage === "stopped" ? chain.neededBytes : null;
  const freeBytes = useFolderAnswer(needed === null ? undefined : chain.target, checkTarget)?.value?.freeBytes ?? null;
  return { freeBytes, fits: needed !== null && freeBytes !== null && freeBytes > needed };
}

/** What is happening now, in one line. */
function useSentence(chain: AutoInstallView, files: DownloadFiles, room: RoomNow): { icon: ReactNode; text: string } {
  const t = useT().torrent;
  const a = t.auto;
  const key = chainSentence(chain, files);
  const hourglass = <Hourglass className="text-faint" aria-hidden />;
  const loader = <VantaLoader size={14} />;
  const stop = <CircleAlert aria-hidden />;
  switch (key) {
    case "queued":
      return { icon: hourglass, text: a.sentence.queued(chain.waitingFor) };
    case "waitingGame":
      return { icon: hourglass, text: a.sentence.waitingGame(chain.waitingFor) };
    case "permission":
      return { icon: <ShieldCheck className="text-brand" aria-hidden />, text: a.sentence.permission };
    case "installing":
    case "verifying":
    case "library":
    case "cleaning":
      return { icon: loader, text: a.sentence[key] };
    case "noSpace": {
      const drive = driveOf(chain.target);
      if (chain.neededBytes === null || room.freeBytes === null || drive === null) return { icon: stop, text: a.sentence.noSpace };
      return room.fits
        ? { icon: <Check className="text-brand" aria-hidden />, text: a.sentence.roomNow(drive, plainSize(room.freeBytes)) }
        : { icon: stop, text: a.sentence.noSpaceFor(plainSize(chain.neededBytes), drive, plainSize(room.freeBytes)) };
    }
    case "ownSetup":
    case "missingFiles":
    case "unsupported":
      return { icon: <PackageOpen className="text-brand" aria-hidden />, text: a.sentence[key] };
    case "noFolder":
      return { icon: stop, text: t.completed.folderMissing };
    case "noSetup":
      return { icon: stop, text: t.completed.unknown };
    case "verifyFailed":
      return { icon: stop, text: a.sentence.verifyFailed(chain.problems) };
    default:
      return { icon: stop, text: a.sentence[key] };
  }
}

/** The running step's bar: the install's own figures, or the check's files. */
function ChainProgress({ completedId, chain }: { completedId: number; chain: AutoInstallView }) {
  const t = useT().torrent;
  const install = useTorrents((s) => (chain.stage === "installing" && s.install?.completedId === completedId ? s.install : null));
  const verify = useTorrents((s) => (chain.stage === "verifying" && s.verify?.completedId === completedId ? s.verify : null));
  if (chain.stage === "installing") {
    const ratio = install ? installRatio(install) : null;
    return (
      <div className="mt-3 flex items-center gap-3">
        <ProgressBar
          value={ratio}
          label={t.install.engine.progressOf(install?.name ?? "")}
          state={install ? installBarState(install) : "normal"}
          work="install"
          className="flex-1"
        />
        <span className="numeric w-[6ch] shrink-0 text-right text-[12px] text-muted-foreground">{ratio !== null ? formatPercent(ratio) : ""}</span>
      </div>
    );
  }
  if (chain.stage === "verifying" && verify) {
    const ratio = verify.bytesTotal > 0 ? verify.bytesDone / verify.bytesTotal : null;
    return (
      <div className="mt-3 flex items-center gap-3">
        <ProgressBar value={ratio} label={t.install.verifying} state="neutral" className="flex-1" />
        <span className="numeric w-[6ch] shrink-0 text-right text-[12px] text-muted-foreground">{ratio !== null ? formatPercent(ratio) : ""}</span>
      </div>
    );
  }
  return null;
}

/** The time left of the running install, for the end of the line. */
function useEta(completedId: number, chain: AutoInstallView): string | null {
  const eta = useTorrents((s) =>
    chain.stage === "installing" && s.install?.completedId === completedId && !s.install.cancelRequested ? s.install.etaSecs : null,
  );
  return eta === null ? null : formatEta(eta);
}

const ICON: Record<ChainAction, ReactNode> = {
  cancel: <X />,
  allow: <ShieldCheck />,
  retry: <RotateCcw />,
  makeRoom: <HardDrive />,
  install: <PackageOpen />,
  details: <ListChecks />,
  watch: <Eye />,
};

/**
 * Steps, the running step's bar, one status line and the buttons; the same
 * height in every stage. `onInstall` opens the download's install dialog (to
 * install it by hand, try again, watch or see why the check failed); `files` =
 * whether there is still something to open it for; `lead`: its main button is
 * the page's filled one.
 */
export function ChainBody({ completedId, chain, files, lead, onInstall }: { completedId: number; chain: AutoInstallView; files: DownloadFiles; lead: boolean; onInstall: () => void }) {
  const t = useT().torrent;
  const a = t.auto;
  const navigate = useUiStore((s) => s.navigate);
  const [busy, setBusy] = useState<ChainAction | null>(null);
  const room = useRoomNow(chain);
  const sentence = useSentence(chain, files, room);
  const eta = useEta(completedId, chain);
  const actions = chainActions(chain, files, room.fits);

  const ask = (action: ChainAction, answer: Promise<unknown>) => {
    setBusy(action);
    void answer.finally(() => setBusy(null));
  };
  const run: Record<ChainAction, () => void> = {
    cancel: () => ask("cancel", ipc.torrents.cancelAutoInstall(completedId).catch(fail(a.cancelFailed))),
    allow: () => ask("allow", retryAutoInstall(completedId)),
    retry: () => ask("retry", retryAutoInstall(completedId)),
    makeRoom: () => navigate("maintenance"),
    install: onInstall,
    details: onInstall,
    watch: onInstall,
  };

  return (
    <>
      <Steps chain={chain} fits={room.fits} />
      <div className="flex min-h-[calc(2lh+--spacing(13.5))] flex-1 flex-col text-[12px] leading-relaxed">
        <ChainProgress completedId={completedId} chain={chain} />
        <CardFoot
          icon={sentence.icon}
          title={chain.target}
          stacked={chain.stage !== "installing" && chain.stage !== "verifying"}
          warning={chainTone(chain, files) === "warning" && !room.fits}
          actions={actions.map((action, i) => {
            const main = i === actions.length - 1 && action !== "cancel";
            const variant = !main ? "ghost" : lead ? "primary" : "secondary";
            return (
              <Button key={action} size="sm" variant={variant} className={cn(variant === "primary" && FILLED)} title={a.actionHints[action]} disabled={busy !== null} onClick={run[action]}>
                {action === busy ? <VantaLoader size={14} tone={variant === "primary" ? "mono" : "brand"} /> : ICON[action]}
                {a.actions[action]}
              </Button>
            );
          })}
        >
          <Dotted text={sentence.text} />
          {eta !== null ? (
            <span className="text-faint">
              <Dot />
              <Rich text={t.eta.left("{eta}")} values={{ eta: <span className="numeric">{eta}</span> }} />
            </span>
          ) : null}
        </CardFoot>
      </div>
    </>
  );
}
