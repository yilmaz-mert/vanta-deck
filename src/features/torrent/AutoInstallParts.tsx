/**
 * "Kur ve unut" (Step 16.17) on screen: the choice in the download
 * confirmation, the mark on a running download, its on/off button, and the
 * chain on a finished download's card. Rust runs the chain; what each stage
 * looks like is decided in `auto-install-view.ts`.
 */
import { Check, CircleAlert, CircleCheck, FolderInput, Hourglass, LibraryBig, PackageCheck, PackageOpen, RotateCcw, ShieldCheck, X } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { requestScan } from "@/app/library";
import { notify } from "@/app/notices";
import { formatEta, formatSize, retryAutoInstall, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { ProgressBar } from "@/components/ui/progress-bar";
import { Switch } from "@/components/ui/switch";
import { useT } from "@/i18n";
import { Dot, Dotted, Rich } from "@/i18n/rich";
import { formatPercent } from "@/lib/format";
import { type AutoInstallView, dialogs, errorMessage, type InstallPlan, ipc, type TorrentRow } from "@/lib/tauri";
import { installBarState, installRatio, neverLoaded } from "@/lib/torrent-summary";
import { revealSoon } from "@/lib/reveal";
import { cn } from "@/lib/utils";
import { type ChainAction, chainActions, chainSentence, chainSteps, chainTone, type DownloadFiles, doneParts, isChainBusy, planEffects } from "./auto-install-view";
import { joinPath } from "./install-options";
import { proposedInstallRoot } from "./InstallTarget";
import { useInstalledGame } from "./use-installed-game";

const fail = (title: string) => (e: unknown) => notify({ tone: "error", title, message: errorMessage(e) });

// ── Confirm dialog ────────────────────────────────────────────────────────

type RootCheck = { state: "idle" | "checking" | "ok" } | { state: "error"; message: string };

export interface AutoInstallChoice {
  /** On, and a folder is known. */
  on: boolean;
  /** `null` while read and when none is known. */
  root: string | null;
  reading: boolean;
  check: RootCheck;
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

/** The switch and its two boxes remember the last choice; the folder is the one installs propose. */
export function useAutoInstallChoice(): AutoInstallChoice {
  const t = useT().torrent.auto;
  const prefs = useUiStore((s) => s.prefs.autoInstall);
  const setPrefs = useUiStore((s) => s.setAutoInstall);
  const [root, setRoot] = useState<string | null>(null);
  const [reading, setReading] = useState(true);
  const [check, setCheck] = useState<RootCheck>({ state: "idle" });
  const on = prefs.on && root !== null;

  useEffect(() => {
    let gone = false;
    void proposedInstallRoot().then((proposed) => {
      if (gone) return;
      setRoot((r) => r ?? proposed);
      setReading(false);
    });
    return () => {
      gone = true;
    };
  }, []);

  // Rust checks the folder again when the download is added; asked here first, a refusal does not use up the preview.
  // Rust checks the game's own folder (root + its name), so a drive root is fine: a stand-in name is checked here.
  useEffect(() => {
    if (!on || root === null) {
      setCheck({ state: "idle" });
      return;
    }
    let gone = false;
    setCheck({ state: "checking" });
    ipc.torrents
      .installTarget(joinPath(root, "Vanta"))
      .then(() => !gone && setCheck({ state: "ok" }))
      .catch((e: unknown) => !gone && setCheck({ state: "error", message: errorMessage(e) }));
    return () => {
      gone = true;
    };
  }, [on, root]);

  const pick = async () => {
    const picked = await dialogs.pickFolder(t.pickTitle);
    if (!picked) return;
    setRoot(picked);
    setPrefs({ on: true });
  };

  return {
    on,
    root,
    reading,
    check,
    wipeSetup: prefs.wipeSetup,
    sleepAfter: prefs.sleepAfter,
    shortcut: prefs.shortcut,
    plan: on && root !== null ? { installRoot: root, wipeSetup: prefs.wipeSetup, sleepAfter: prefs.sleepAfter, shortcut: prefs.shortcut } : null,
    blocked: on && check.state !== "ok",
    setOn: (value) => setPrefs({ on: value }),
    setWipeSetup: (value) => setPrefs({ wipeSetup: value }),
    setSleepAfter: (value) => setPrefs({ sleepAfter: value }),
    setShortcut: (value) => setPrefs({ shortcut: value }),
    pick,
  };
}

/** Design A: a switch in the dialog's body; its options open under it. */
export function AutoInstallSection({ choice, setupBytes, disabled }: { choice: AutoInstallChoice; setupBytes: number; disabled: boolean }) {
  const t = useT();
  const a = t.torrent.auto;
  const noRoot = !choice.reading && choice.root === null;
  const options = useRef<HTMLDivElement>(null);
  const turn = (on: boolean) => {
    choice.setOn(on);
    if (on) revealSoon(options);
  };
  return (
    <div className="border-t border-hairline pt-4">
      <div className="flex items-start gap-4">
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-medium text-foreground">{a.title}</p>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">{noRoot ? a.noRoot : a.intro}</p>
        </div>
        {noRoot ? (
          <Button size="sm" onClick={() => void choice.pick()} disabled={disabled}>
            <FolderInput />
            {a.pick}
          </Button>
        ) : null}
        <Switch
          className="mt-0.5"
          checked={choice.on}
          onCheckedChange={turn}
          disabled={disabled || choice.root === null}
          aria-label={a.title}
        />
      </div>
      {/* Only while it is on: the options come in (opacity, transform), the dialog grows smoothly (`DialogContent resizes`) or its body scrolls to them. */}
      {choice.on && choice.root !== null ? (
        <div ref={options} className="reveal-in mt-3 flex flex-col gap-2.5 rounded-xl border border-hairline bg-canvas px-4 py-3">
          <div className="flex items-center gap-3">
            <span className="w-[13ch] shrink-0 text-[12px] text-faint">{a.where}</span>
            <span className="min-w-0 flex-1 truncate text-[13px] text-foreground" title={`${choice.root}\n${a.whereHint}`}>
              <span className="numeric select-text">{choice.root}</span>
              <span className="text-faint"> {a.withName}</span>
            </span>
            <Button size="sm" variant="ghost" onClick={() => void choice.pick()} disabled={disabled}>
              <FolderInput />
              {t.common.change}
            </Button>
          </div>
          {choice.check.state === "error" ? (
            <p role="alert" className="-mt-1 flex items-start gap-1.5 text-[12px] leading-relaxed text-destructive">
              <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
              {choice.check.message}
            </p>
          ) : null}
          <label className="flex cursor-pointer items-center gap-3 text-[13px] text-foreground">
            <input
              type="checkbox"
              className="size-4 shrink-0 accent-brand"
              checked={choice.wipeSetup}
              onChange={() => choice.setWipeSetup(!choice.wipeSetup)}
              disabled={disabled}
            />
            <span className="min-w-0 flex-1">{a.wipe}</span>
            <span className="numeric shrink-0 text-[12px] text-muted-foreground">{formatSize(setupBytes)}</span>
          </label>
          <label className="flex cursor-pointer items-center gap-3 text-[13px] text-foreground" title={a.shortcutHint}>
            <input
              type="checkbox"
              className="size-4 shrink-0 accent-brand"
              checked={choice.shortcut}
              onChange={() => choice.setShortcut(!choice.shortcut)}
              disabled={disabled}
            />
            <span className="min-w-0 flex-1">{a.shortcut}</span>
          </label>
          <label className="flex cursor-pointer items-center gap-3 text-[13px] text-foreground">
            <input
              type="checkbox"
              className="size-4 shrink-0 accent-brand"
              checked={choice.sleepAfter}
              onChange={() => choice.setSleepAfter(!choice.sleepAfter)}
              disabled={disabled}
            />
            <span className="min-w-0 flex-1">{a.sleep}</span>
          </label>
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

function Steps({ chain }: { chain: AutoInstallView }) {
  const a = useT().torrent.auto;
  const steps = chainSteps(chain);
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
            ) : state === "stop" ? (
              <CircleAlert className="size-3.5" aria-hidden />
            ) : (
              <span aria-hidden className="mx-[3px] size-1.5 rounded-full bg-current opacity-60" />
            )}
            {a.steps[key]}
          </span>
        </li>
      ))}
    </ol>
  );
}

/** What is happening now, in one line. */
function useSentence(chain: AutoInstallView, files: DownloadFiles, game: string | null | undefined): { icon: ReactNode; text: string } {
  const t = useT().torrent;
  const a = t.auto;
  const key = chainSentence(chain, files);
  const hourglass = <Hourglass className="size-3.5 shrink-0 text-faint" aria-hidden />;
  const loader = <VantaLoader size={14} />;
  const stop = <CircleAlert className="size-3.5 shrink-0" aria-hidden />;
  switch (key) {
    case "queued":
      return { icon: hourglass, text: a.sentence.queued(chain.waitingFor) };
    case "waitingGame":
      return { icon: hourglass, text: a.sentence.waitingGame(chain.waitingFor) };
    case "permission":
      return { icon: <ShieldCheck className="size-3.5 shrink-0 text-brand" aria-hidden />, text: a.sentence.permission };
    case "installing":
    case "verifying":
    case "library":
    case "cleaning":
      return { icon: loader, text: a.sentence[key] };
    case "done": {
      const parts = doneParts(chain, game).map((part) => (part === "wiped" ? a.done.wiped(formatSize(chain.setupBytes)) : a.done[part]));
      return { icon: <Check className="size-3.5 shrink-0 text-brand" aria-hidden />, text: [a.sentence.done, ...parts].join(" · ") };
    }
    case "ownSetup":
    case "missingFiles":
    case "unsupported":
      return { icon: <PackageOpen className="size-3.5 shrink-0 text-brand" aria-hidden />, text: a.sentence[key] };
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

const VARIANT: Record<ChainAction, "primary" | "secondary" | "ghost"> = {
  cancel: "ghost",
  allow: "primary",
  retry: "primary",
  install: "primary",
  details: "secondary",
  watch: "secondary",
  openGame: "ghost",
  addToLibrary: "secondary",
};

/**
 * Steps, the running step's bar, one status line and the buttons. `onInstall`
 * opens the download's install dialog (to install it by hand, try again,
 * watch or see why the check failed); `files` = whether there is still
 * something to open it for; `name` = the game's, as the download gives it.
 */
export function ChainBody({
  completedId,
  name,
  chain,
  files,
  onInstall,
}: {
  completedId: number;
  name: string;
  chain: AutoInstallView;
  files: DownloadFiles;
  onInstall: () => void;
}) {
  const t = useT().torrent;
  const a = t.auto;
  const openGame = useUiStore((s) => s.openGame);
  const [busy, setBusy] = useState<ChainAction | null>(null);
  const game = useInstalledGame(chain.stage === "done" ? chain.target : null, name, chain.gameId);
  const sentence = useSentence(chain, files, game);
  const eta = useEta(completedId, chain);
  const warning = chainTone(chain, files) === "warning";

  const ask = (action: ChainAction, answer: Promise<unknown>) => {
    setBusy(action);
    void answer.finally(() => setBusy(null));
  };
  const run: Record<ChainAction, () => void> = {
    cancel: () => ask("cancel", ipc.torrents.cancelAutoInstall(completedId).catch(fail(a.cancelFailed))),
    allow: () => ask("allow", retryAutoInstall(completedId)),
    retry: () => ask("retry", retryAutoInstall(completedId)),
    install: onInstall,
    details: onInstall,
    watch: onInstall,
    openGame: () => {
      const id = game ?? chain.gameId;
      if (id !== null) openGame(id);
    },
    addToLibrary: () => requestScan(chain.target, true),
  };
  const icon: Record<ChainAction, ReactNode> = {
    cancel: <X />,
    allow: <ShieldCheck />,
    retry: <RotateCcw />,
    install: <PackageOpen />,
    details: null,
    watch: null,
    openGame: <LibraryBig />,
    addToLibrary: <LibraryBig />,
  };

  return (
    <>
      {/* Done, the sentence below says it all (installed, in the library, setup files removed). */}
      {chain.stage === "done" ? null : <Steps chain={chain} />}
      <ChainProgress completedId={completedId} chain={chain} />
      {/* Room for two lines from the start: a press that shortens the sentence does not pull up the cards below. */}
      <div className={cn("mt-auto flex min-w-0 items-center gap-3 pt-3 text-[12px] leading-relaxed", chain.stage !== "done" && "min-h-[calc(2lh+--spacing(3))]")}>
        <span className={cn("flex min-w-0 items-start gap-1.5", warning ? "text-warning" : "text-muted-foreground")} title={chain.target}>
          <span className="mt-[2px] shrink-0">{sentence.icon}</span>
          <span className="min-w-0">
            <Dotted text={sentence.text} />
            {eta !== null ? (
              <span className="text-faint">
                <Dot />
                <Rich text={t.eta.left("{eta}")} values={{ eta: <span className="numeric">{eta}</span> }} />
              </span>
            ) : null}
          </span>
        </span>
        <span className="ml-auto flex shrink-0 items-center gap-1">
          {chainActions(chain, files, game).map((action) => (
            <Button key={action} size="sm" variant={VARIANT[action]} disabled={busy !== null} onClick={run[action]}>
              {action === busy ? <VantaLoader size={14} tone={VARIANT[action] === "primary" ? "mono" : "brand"} /> : icon[action]}
              {a.actions[action]}
            </Button>
          ))}
        </span>
      </div>
    </>
  );
}
