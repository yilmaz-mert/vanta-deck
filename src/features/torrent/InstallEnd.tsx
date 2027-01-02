/** The end of an install: "Oyna", or the one thing that went wrong and the one button for it. */
import {
  AppWindow,
  CircleAlert,
  CircleCheck,
  CircleHelp,
  Download,
  FolderSearch,
  LibraryBig,
  ListPlus,
  type LucideIcon,
  Package,
  PackageOpen,
  PackageX,
  Play,
  RotateCcw,
  ShieldAlert,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { type ReactNode, useState } from "react";
import { launchGame, pickAndScan, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { formatSize } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { GameCover } from "@/components/game/GameCover";
import { Button } from "@/components/ui/button";
import { DialogBody, DialogFooter } from "@/components/ui/dialog";
import { Figure } from "@/components/ui/figure";
import { getT, type Messages, useT } from "@/i18n";
import { Dotted, Rich } from "@/i18n/rich";
import { wizardFailure } from "@/lib/install-progress";
import { type CompletedDownload, errorMessage, type InstallProgress, ipc, type PartialInstall, type VerifyReport } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { CheckLine, Disclosure, Extra, problemsIn } from "./InstallBits";
import { lastReport } from "./InstallSetup";
import { downloadAgain } from "./install-start";
import { missingRuntimes } from "./install-options";
import { canCleanPartial, type StopReason, type WayOn, wayOnFrom } from "./install-view";

type T = Messages["torrent"]["install"];

/** Something can still be installed from it. */
const canStart = (item: CompletedDownload) => item.present && item.setups.length > 0;

/** The downloaded files are there, and are nothing but downloaded files. */
const hasSetup = (item: CompletedDownload) => canStart(item) && !item.inPlace && !item.holdsGame && !item.setupWiped;

// ── It is ready ───────────────────────────────────────────────────────────

export function ReadyView({
  item,
  install,
  gameId,
  onNext,
  onBad,
  onClose,
}: {
  item: CompletedDownload;
  install: InstallProgress | null;
  /** The library's game there; its list may have it a moment later. */
  gameId: string | null;
  /** To another installer of the same download. */
  onNext: () => void;
  onBad: (report: VerifyReport) => void;
  onClose: () => void;
}) {
  const t = useT();
  const r = t.torrent.install.ready;
  const chain = item.autoInstall;
  const game = useLibrary((s) => s.games.find((g) => g.id === gameId) ?? null);
  const [freed, setFreed] = useState<number | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [checking, setChecking] = useState(false);
  const report = lastReport(item.id);
  const missing = report ? missingRuntimes(report) : [];

  const gone = freed ?? (chain?.wiped ? chain.setupBytes : install?.setupFate === "deleted" ? install.setupFreed : null);
  const already = (install?.library ?? chain?.library) === "already";
  const result = [gameId === null ? r.installed : already ? r.already : r.added, ...(gone !== null && gone > 0 ? [r.freed(formatSize(gone))] : [])].join(" · ");
  const why = install?.setupFate === "failed" ? "failed" : chain?.unchecked || install?.setupFate === "unchecked" ? "unchecked" : "none";
  // The engine compares every file while it installs; nothing did for the game's own setup.
  const uncheckedOwn = install?.engine === "wizard" && install.hasInstalledManifest;
  const cover = game ?? { id: item.suggestedName, title: item.suggestedName, coverPath: null };

  const deleteSetup = async () => {
    setDeleting(true);
    try {
      setFreed((await ipc.torrents.deleteSetup(item.id)).freed);
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.install.cleanFailed, message: errorMessage(e) });
    }
    setDeleting(false);
  };

  return (
    <>
      <DialogBody>
        <div className="flex items-center gap-5">
          <GameCover game={cover} eager className="w-28 shrink-0 rounded-lg border border-card-border" />
          <div className="min-w-0 flex-1">
            <p className="line-clamp-2 text-[20px] leading-snug font-semibold tracking-[-0.015em] text-foreground">{cover.title}</p>
            <p role="status" className="mt-2 flex items-start gap-2 text-[13px] leading-relaxed text-muted-foreground tabular-nums">
              <CircleCheck className="mt-[3px] size-4 shrink-0" aria-hidden />
              <span>
                <Dotted text={result} />
              </span>
            </p>
          </div>
        </div>
        {missing.length > 0 ? (
          <Extra
            icon={Package}
            text={r.runtime(missing.map((m) => m.label).join(", "))}
            action={r.runtimeGo}
            actionIcon={<Package />}
            onAction={() => {
              onClose();
              useUiStore.getState().navigate("maintenance");
            }}
          />
        ) : null}
        {uncheckedOwn ? (
          <div className="mt-5 border-t border-hairline pt-4">
            <CheckLine completedId={item.id} title={r.check} hint={r.checkHint} run={() => ipc.torrents.verifyInstalled(item.id)} disabled={deleting} onBusy={setChecking} onBad={onBad} />
          </div>
        ) : null}
        {item.setups.length > 1 && hasSetup(item) && freed === null ? <Extra icon={ListPlus} text={r.more} action={r.moreGo} actionIcon={<PackageOpen />} disabled={deleting || checking} onAction={onNext} /> : null}
        {hasSetup(item) && freed === null ? (
          <Extra
            icon={PackageOpen}
            text={r.kept(formatSize(item.totalBytes))}
            hint={r.keptWhy[why]}
            action={r.delete}
            actionIcon={<Trash2 />}
            busy={deleting}
            disabled={checking}
            ask={{ text: r.deleteAsk, yes: r.deleteYes }}
            onAction={() => void deleteSetup()}
          />
        ) : null}
      </DialogBody>
      <DialogFooter className="justify-end">
        {gameId === null ? (
          <Button onClick={onClose}>{t.common.close}</Button>
        ) : (
          <>
            <Button
              onClick={() => {
                onClose();
                useUiStore.getState().openGame(gameId);
              }}
            >
              <LibraryBig />
              {t.torrent.auto.actions.openGame}
            </Button>
            <Button
              variant="primary"
              disabled={game === null}
              onClick={() => {
                if (game === null) return;
                onClose();
                void launchGame(game);
              }}
            >
              <Play className="fill-primary-foreground stroke-primary-foreground" />
              {t.library.play}
            </Button>
          </>
        )}
      </DialogFooter>
    </>
  );
}

// ── It stopped ────────────────────────────────────────────────────────────

interface Said {
  icon: LucideIcon;
  tone: string;
  cause: string;
  body: string;
}

function said(s: T, why: StopReason, install: InstallProgress | null, problems: number | null): Said {
  const bad = { icon: CircleAlert, tone: "text-destructive" };
  const open = { icon: CircleHelp, tone: "text-muted-foreground" };
  const x = s.stop;
  switch (why) {
    case "denied":
      return { icon: ShieldAlert, tone: "text-muted-foreground", cause: x.denied, body: x.deniedBody };
    case "damaged":
      return { icon: PackageX, tone: "text-destructive", cause: x.damaged(problems), body: x.damagedBody };
    case "engine":
      return { ...bad, cause: x.engine, body: x.engineBody };
    case "own":
      return { ...bad, cause: wizardFailure(s, install?.exitCode ?? null), body: x.ownBody };
    case "cancelled":
      return { ...open, icon: CircleAlert, cause: install?.engine === "wizard" ? x.closed : x.cancelled, body: x.stays };
    case "interrupted":
      return { ...open, icon: CircleAlert, cause: x.interrupted, body: x.stays };
    case "unsure":
      return { ...open, cause: x.unsure, body: x.unsureBody };
    case "dismissed":
      return { ...open, cause: x.dismissed, body: x.dismissedBody };
    case "elsewhere":
      return { ...open, cause: x.elsewhere, body: x.elsewhereBody };
  }
}

export const stopTitle = (s: T, why: StopReason): string => {
  const x = s.stop.titles;
  switch (why) {
    case "denied":
      return x.denied;
    case "damaged":
      return x.damaged;
    case "cancelled":
      return x.cancelled;
    case "unsure":
    case "dismissed":
    case "elsewhere":
      return x.unsure;
    default:
      return x.failed;
  }
};

function Cause({ icon: Icon, tone, cause, body, children }: Said & { children?: ReactNode }) {
  return (
    <div className="flex items-start gap-2">
      <Icon className={cn("mt-0.5 size-5 shrink-0", tone)} strokeWidth={1.75} aria-hidden />
      <div className="min-w-0 flex-1">
        <p className="text-[15px] leading-snug font-medium text-foreground tabular-nums">{cause}</p>
        <p className="mt-1.5 max-w-[62ch] text-[13px] leading-relaxed text-muted-foreground">{body}</p>
        {children}
      </div>
    </div>
  );
}

/** What was written down about it: file names and the installer's own words, as they are. */
function Lines({ lines }: { lines: string[] }) {
  const s = useT().torrent.install.stop;
  if (lines.length === 0) return null;
  return (
    <Disclosure label={s.details} className="mt-3">
      <ul className="numeric max-h-32 space-y-1 overflow-y-auto pl-7 text-[12px] text-muted-foreground select-text">
        {lines.map((line, i) => (
          // The log may repeat a line; its order is the identity.
          // biome-ignore lint/suspicious/noArrayIndexKey: ordered, append-only list
          <li key={i} className="break-words">
            {line}
          </li>
        ))}
      </ul>
    </Disclosure>
  );
}

export function StopView({
  item,
  install,
  why,
  found,
  gameId,
  starting,
  onWay,
  onBad,
  onCleaned,
  onClose,
}: {
  item: CompletedDownload;
  install: InstallProgress | null;
  why: StopReason;
  /** What the check of the installed game found. */
  found: VerifyReport | null;
  /** The library's game there, if any. */
  gameId: string | null;
  starting: boolean;
  onWay: (way: WayOn) => void;
  onBad: (report: VerifyReport) => void;
  /** The unfinished install is gone. */
  onCleaned: () => void;
  onClose: () => void;
}) {
  const t = useT();
  const i = t.torrent.install;
  const s = i.stop;
  const [partial, setPartial] = useState<PartialInstall | null>(null);
  const [cleaning, setCleaning] = useState(false);
  const [checking, setChecking] = useState(false);
  const empty = install === null || install.writtenBytes === 0;
  const report = why === "denied" ? null : (install?.report ?? null);
  const count = found !== null ? problemsIn(found) : item.autoInstall?.problems ?? (report && report.problemCount > 0 ? report.problemCount : null);
  const lines = [
    ...(found?.problems ?? []),
    ...(report?.error ? [report.error] : []),
    ...(report?.problems ?? []),
    ...(report?.messages.map((m) => m.text) ?? []),
    ...(why === "own" && install?.exitCode !== null && install?.exitCode !== undefined ? [s.exitCode(install.exitCode)] : []),
  ];
  // Whether the download itself is whole: the first question after a failure.
  const canCheck = (why === "engine" || why === "own" || why === "damaged") && item.present && item.setups[0]?.hasMd5 === true;
  const busy = starting || cleaning || checking;
  const cause = said(i, why, install, count);

  const askClean = async () => {
    setCleaning(true);
    try {
      setPartial(await ipc.torrents.installPartialInfo(item.id));
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.install.stop.partialReadFailed, message: errorMessage(e) });
    }
    setCleaning(false);
  };
  const clean = async (folder: string) => {
    setCleaning(true);
    try {
      const freed = await ipc.torrents.installCleanPartial(item.id);
      notify({ tone: "success", title: getT().torrent.install.stop.partialCleaned(formatSize(freed)), message: folder });
      onCleaned();
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.install.stop.partialFailed, message: errorMessage(e) });
      setCleaning(false);
    }
  };

  if (partial !== null) {
    return (
      <>
        <DialogBody>
          <div role="alert" className="rounded-xl border border-warning/40 bg-warning/10 px-5 py-4">
            <p className="text-[15px] font-medium text-foreground">{s.partialTitle}</p>
            <p className="numeric mt-2 text-[13px] leading-relaxed break-all text-foreground select-text">{partial.target}</p>
            <p className="mt-1 text-[13px] text-muted-foreground tabular-nums">
              <Rich text={s.partialContents(partial.files, "{size}")} values={{ size: <span className="numeric"><Figure>{formatSize(partial.bytes)}</Figure></span> }} />
            </p>
            <p className="mt-2.5 text-[13px] leading-relaxed text-foreground">{s.partialWarning}</p>
            {why === "unsure" ? (
              <p className="mt-2 flex items-start gap-1.5 text-[13px] leading-relaxed text-warning">
                <CircleAlert className="mt-[3px] size-3.5 shrink-0" aria-hidden />
                {s.partialUnsure}
              </p>
            ) : null}
          </div>
        </DialogBody>
        <DialogFooter className="justify-end">
          <Button variant="ghost" autoFocus onClick={() => setPartial(null)} disabled={cleaning}>
            {t.common.cancel}
          </Button>
          <Button variant="danger" onClick={() => void clean(partial.target)} disabled={cleaning}>
            {cleaning ? <VantaLoader size={16} tone="mono" /> : <Trash2 />}
            {s.partialYes}
          </Button>
        </DialogFooter>
      </>
    );
  }

  const ways: Record<WayOn, { icon: ReactNode; label: string }> = {
    allow: { icon: <ShieldCheck />, label: s.allow },
    own: { icon: <AppWindow />, label: s.ownUse },
    again: { icon: <RotateCcw />, label: s.again },
    add: { icon: <LibraryBig />, label: s.add },
    show: { icon: <FolderSearch />, label: s.show },
  };
  const way = wayOnFrom(why, empty);
  const there = canStart(item);
  /** Every way but these two starts from the downloaded files. */
  const open = there || way === "add" || way === "show";
  const go = (to: WayOn) => {
    if (to !== "show") return onWay(to);
    onClose();
    void pickAndScan();
  };
  const other = ((): { label: string; run: () => void } => {
    if (why === "damaged" && gameId !== null) {
      return {
        label: t.torrent.auto.actions.openGame,
        run: () => {
          onClose();
          useUiStore.getState().openGame(gameId);
        },
      };
    }
    if (why === "damaged" && !empty) return { label: s.addAnyway, run: () => onWay("add") };
    // The files are still there to try again with; where that is the main button, closing is the other one.
    return way === "again" || way === "allow" || !there ? { label: t.common.close, run: onClose } : { label: s.again, run: () => onWay("again") };
  })();

  return (
    <>
      <DialogBody>
        <Cause {...cause} body={open ? cause.body : s.gone}>
          <Lines lines={lines} />
        </Cause>
        {canCheck ? (
          <div className="mt-5 border-t border-hairline pt-4">
            <CheckLine completedId={item.id} title={i.setup.check} hint={i.setup.checkHint} run={() => ipc.torrents.verifySetup(item.id)} disabled={starting || cleaning} onBusy={setChecking} onBad={onBad} />
          </div>
        ) : null}
        {why !== "denied" && canCleanPartial(install) && install !== null ? (
          <Extra icon={PackageOpen} text={s.leftovers(formatSize(install.writtenBytes))} action={i.ready.delete} actionIcon={<Trash2 />} busy={cleaning} disabled={starting || checking} onAction={() => void askClean()} />
        ) : null}
      </DialogBody>
      <DialogFooter>
        {starting ? (
          <p role="status" className="mr-auto flex min-w-0 items-center gap-2 text-[12px] leading-snug text-foreground">
            <ShieldCheck className="size-4 shrink-0" aria-hidden />
            {i.setup.asking}
          </p>
        ) : null}
        <Button variant="ghost" className={cn(!starting && "ml-auto")} onClick={other.run} disabled={busy}>
          {other.label}
        </Button>
        {open ? (
          <Button variant="primary" className={cn(starting && "disabled:opacity-100")} onClick={() => go(way)} disabled={busy}>
            {starting ? <VantaLoader size={16} tone="mono" /> : ways[way].icon}
            {ways[way].label}
          </Button>
        ) : null}
      </DialogFooter>
    </>
  );
}

// ── The download is damaged ───────────────────────────────────────────────

export function DamagedDownload({ item, report, onAnyway, onClose }: { item: CompletedDownload; report: VerifyReport; onAnyway: () => void; onClose: () => void }) {
  const t = useT();
  const s = t.torrent.install.stop;
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const again = async () => {
    setBusy(true);
    if (await downloadAgain(item)) onClose();
    else setBusy(false);
  };
  return (
    <>
      <DialogBody>
        <Cause icon={PackageX} tone="text-destructive" cause={s.download(problemsIn(report))} body={s.downloadBody}>
          <Lines lines={report.problems} />
        </Cause>
      </DialogBody>
      <DialogFooter className="justify-end">
        {asking ? (
          <>
            <p role="alert" className="mr-auto min-w-0 text-[12px] leading-snug text-foreground">
              {s.downloadAsk(formatSize(item.totalBytes))}
            </p>
            <Button variant="danger" onClick={() => void again()} disabled={busy}>
              {busy ? <VantaLoader size={16} tone="mono" /> : <Download />}
              {s.downloadYes}
            </Button>
            <Button variant="ghost" autoFocus onClick={() => setAsking(false)} disabled={busy}>
              {t.common.cancel}
            </Button>
          </>
        ) : (
          <>
            <Button variant="ghost" onClick={onAnyway}>
              {t.torrent.install.setup.anyway}
            </Button>
            <Button variant="primary" onClick={() => setAsking(true)}>
              <Download />
              {s.downloadAgain}
            </Button>
          </>
        )}
      </DialogFooter>
    </>
  );
}
