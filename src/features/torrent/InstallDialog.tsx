/**
 * The install window, from "Kur" to "Oyna". Nothing runs until its button is
 * pressed: Rust finds the download's own installer by id, checks the folder
 * and builds the arguments itself. What it shows is `install-view.ts`'s
 * answer; the views are in the files beside it (`InstallSetup`,
 * `InstallRunning`, `InstallPick`, `InstallEnd`).
 */
import { type ReactNode, useEffect, useState } from "react";
import { retryAutoInstall, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { useT } from "@/i18n";
import type { CompletedDownload, VerifyReport } from "@/lib/tauri";
import { DamagedDownload, ReadyView, StopView, stopTitle } from "./InstallEnd";
import { PickView } from "./InstallPick";
import { OwnOpenView, RunView } from "./InstallRunning";
import { SetupView } from "./InstallSetup";
import { type Start, startInstall } from "./install-start";
import { type View, viewOf, type WayOn } from "./install-view";
import { useInstalledGame } from "./use-installed-game";

/**
 * `item` opens it. It stays open until it is closed, although the download may
 * leave the list meanwhile: that is what a good end looks like.
 * `again`: starts at the first page also after an earlier install.
 */
export function InstallDialog({ item, again = false, onClose }: { item: CompletedDownload | null; again?: boolean; onClose: () => void }) {
  return (
    <Dialog open={item !== null} onOpenChange={(open) => (open ? undefined : onClose())}>
      {item !== null ? <InstallWindow key={item.id} opened={item} again={again} onClose={onClose} /> : null}
    </Dialog>
  );
}

type Shown = View | { kind: "download"; report: VerifyReport };

function InstallWindow({ opened, again, onClose }: { opened: CompletedDownload; again: boolean; onClose: () => void }) {
  const { install: t, auto } = useT().torrent;
  const listed = useTorrents((s) => s.completed?.find((c) => c.id === opened.id) ?? null);
  const [last, setLast] = useState(opened);
  if (listed !== null && listed !== last) setLast(listed);
  const item = listed ?? gone(last);
  const chain = item.autoInstall;
  const install = useTorrents((s) => (s.install?.completedId === item.id ? s.install : null));

  useEffect(() => {
    useTorrents.setState({ installShown: opened.id });
    return () => useTorrents.setState({ installShown: null });
  }, [opened.id]);

  /** The user is back at the first page: how the earlier install ended is behind them. */
  const [past, setPast] = useState(again);
  const [start, setStart] = useState<Start | null>(null);
  const [starting, setStarting] = useState(false);
  /** The installer to go on with after a good end. */
  const [next, setNext] = useState<string | null>(null);
  const [denied, setDenied] = useState(false);
  const [adding, setAdding] = useState(false);
  /** The game the user added here; `anyway`: although the install did not end well. */
  const [picked, setPicked] = useState<{ id: string | null; anyway: boolean } | null>(null);
  const [bad, setBad] = useState<VerifyReport | null>(null);
  const [anyway, setAnyway] = useState(false);
  /** Checked at the end: files of the installed game are not whole. */
  const [broken, setBroken] = useState<VerifyReport | null>(null);

  const target = install?.target ?? chain?.target ?? item.installed?.folder ?? "";
  const game = useInstalledGame(target === "" ? null : target, item.suggestedName, picked?.id ?? install?.gameId ?? chain?.gameId);
  const live = viewOf(chain, install, game);
  const running = live.kind === "run" || live.kind === "ownOpen" || live.kind === "wait";
  if (running && (past || denied || adding)) {
    setPast(false);
    setDenied(false);
    setAdding(false);
  }

  const view = ((): Shown => {
    if (running) return live;
    if (denied) return { kind: "stop", why: "denied" };
    if (bad !== null && !anyway) return { kind: "download", report: bad };
    if (adding) return { kind: "pick" };
    if (past) return { kind: "setup" };
    if (broken !== null) return { kind: "stop", why: "damaged" };
    return picked !== null && (live.kind === "pick" || (live.kind === "stop" && picked.anyway)) ? { kind: "ready" } : live;
  })();

  const found = (report: VerifyReport) => {
    setBad(report);
    setAnyway(false);
  };
  const begin = async (wanted: Start) => {
    if (starting) return;
    setStart(wanted);
    setNext(null);
    setPicked(null);
    setBroken(null);
    setStarting(true);
    const answer = await startInstall(item.id, wanted);
    if (answer === "started") setPast(false);
    setDenied(answer === "denied");
    setStarting(false);
  };
  const installNext = () => {
    const ran = Math.max(0, item.setups.findIndex((s) => s.relativePath === start?.options.setup));
    setNext(item.setups[ran + 1]?.relativePath ?? null);
    void go("again");
  };
  const go = async (way: WayOn) => {
    switch (way) {
      case "allow":
        if (start !== null) return begin(start);
        setStarting(true);
        await retryAutoInstall(item.id);
        return setStarting(false);
      case "own":
        return begin({ target, options: { engine: "wizard", shortcut: useUiStore.getState().prefs.autoInstall.shortcut } });
      case "add":
        return setAdding(true);
      default:
        setDenied(false);
        setAdding(false);
        setPicked(null);
        return setPast(true);
    }
  };

  const name = item.suggestedName;
  const [title, description]: [string, ReactNode?] = (() => {
    switch (view.kind) {
      case "setup":
        return [t.setup.title, name];
      case "wait":
        return [chain?.stage === "permission" ? auto.badge.permission : t.run.waiting, name];
      case "ownOpen":
      case "run":
        return [t.run.title(name)];
      case "pick":
        return [t.which.title, t.which.body(name)];
      case "ready":
        return [t.ready.title];
      case "download":
        return [t.stop.titles.download, name];
      case "stop":
        return [stopTitle(t, view.why), name];
    }
  })();

  return (
    <DialogContent title={title} description={description} resizes className="max-h-[min(760px,calc(100vh-64px))]">
      {/* The page changes by itself: its new title is read out. */}
      <p role="status" className="sr-only">
        {title}
      </p>
      {view.kind === "setup" ? (
        <SetupView item={item} starting={starting} anyway={anyway} first={next ?? start?.options.setup ?? null} onStart={(wanted) => void begin(wanted)} onBad={found} onClose={onClose} />
      ) : view.kind === "ownOpen" && install !== null ? (
        <OwnOpenView item={item} install={install} setup={start?.options.setup ?? null} onClose={onClose} />
      ) : view.kind === "run" || view.kind === "wait" ? (
        <RunView item={item} install={install} step={view.kind === "run" ? view.step : null} onClose={onClose} />
      ) : view.kind === "pick" ? (
        <PickView
          title={name}
          target={target}
          onDone={(id) => {
            setPicked({ id, anyway: adding });
            setAdding(false);
          }}
        />
      ) : view.kind === "ready" ? (
        <ReadyView item={item} install={install} gameId={picked?.id ?? game ?? null} onNext={installNext} onBad={setBroken} onClose={onClose} />
      ) : view.kind === "download" ? (
        <DamagedDownload
          item={item}
          report={view.report}
          onAnyway={() => {
            setAnyway(true);
            setPast(true);
          }}
          onClose={onClose}
        />
      ) : view.kind === "stop" ? (
        <StopView
          item={item}
          install={install}
          why={view.why}
          found={broken}
          gameId={game ?? null}
          starting={starting}
          onWay={(way) => void go(way)}
          onBad={found}
          onCleaned={() => {
            // The cleaned run is over: nothing is left of it to tell.
            useTorrents.setState({ install: null });
            setPast(true);
          }}
          onClose={onClose}
        />
      ) : null}
    </DialogContent>
  );
}

/** A download that left the list: its files went, or it is no longer followed. */
const gone = (item: CompletedDownload): CompletedDownload => ({ ...item, present: false, setups: [] });
