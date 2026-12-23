import { AppWindow, CircleAlert, CloudUpload, ExternalLink, FolderOpen, Info, Trash2, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { backupGame, loadCloudGames, useCloud } from "@/app/cloud";
import { attemptDone, formatBytes } from "@/app/library";
import { closeUninstall, forgetGame, ignoreGame, startUninstall, type UninstallTarget, useUninstall, whyStayed } from "@/app/uninstall";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Fact } from "@/components/game/MoveProgress";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { formatCount, getT, useT } from "@/i18n";
import { isActivePhase } from "@/lib/cloud-sync";
import { STORE_NAME } from "@/lib/stores";
import { errorMessage, ipc, type Store, type UninstallMethod, type UninstallPlan, type UninstallReport } from "@/lib/tauri";
import { byHand, onlyLinksLeft, planOnReturn, type RemovalChoice, removalChoice, saveAdvice, type UninstallEnd } from "@/lib/uninstall-rules";
import { cn } from "@/lib/utils";
import { innerFolder, isSteamManaged, storeRecordLeftBehind, storeStillLists } from "./move-rules";

/**
 * The one place a game is removed: from the disk, or only from the library.
 * How it leaves the disk is read first (`library::uninstall` in Rust), then
 * Steam, its own uninstaller or Windows does it; only a folder nobody else is
 * responsible for is deleted here, after a second question. Closing the dialog
 * does not stop the work (`app/uninstall` follows it). Files Vanta could not
 * delete the user deletes in Explorer; back here the folder is looked at again.
 */
export function UninstallDialog() {
  const target = useUninstall((s) => s.target);
  return (
    <Dialog open={target !== null} onOpenChange={(open) => (open ? undefined : closeUninstall())}>
      {target ? <Removal key={target.id} game={target} /> : null}
    </Dialog>
  );
}

/** `gone`: the folder went by hand; `plan` stays what was shown before, and holds its place. */
type PlanRead = { plan: UninstallPlan | null; error: string | null; gone: UninstallPlan | null };
const UNREAD: PlanRead = { plan: null, error: null, gone: null };

/**
 * The plan of this game, read again after every try: what is on the disk may
 * be new. `follows`: read again too whenever the window gets the focus back;
 * what is shown stays until the new answer is there, also when it fails.
 */
function usePlan(gameId: string, working: boolean, follows: boolean): PlanRead {
  const [read, setRead] = useState<PlanRead>(UNREAD);
  useEffect(() => {
    setRead(UNREAD);
    if (working) return;
    // Only the answer to the newest question counts, and none after this effect.
    let newest = 0;
    const look = () => {
      newest += 1;
      const mine = newest;
      ipc.library
        .uninstallPlan(gameId)
        .then((plan) => {
          if (mine !== newest) return;
          setRead((shown) => (follows && plan.method === "record" ? { ...shown, gone: plan } : { plan: planOnReturn(shown.plan, plan), error: null, gone: null }));
        })
        .catch((e: unknown) => {
          if (mine !== newest) return;
          setRead((shown) => (shown.plan === null && shown.gone === null ? { ...UNREAD, error: errorMessage(e) } : shown));
        });
    };
    look();
    if (follows) window.addEventListener("focus", look);
    return () => {
      newest = -1;
      window.removeEventListener("focus", look);
    };
  }, [gameId, working, follows]);
  return read;
}

function Removal({ game }: { game: UninstallTarget }) {
  const t = useT();
  const u = t.library.uninstall;
  const method = useUninstall((s) => (s.working?.gameId === game.id ? s.working.method : null));
  const ended = useUninstall((s) => (s.ended?.gameId === game.id ? s.ended : null));
  const failure = useUninstall((s) => (s.failure?.gameId === game.id ? s.failure : null));
  // Only taking the entry out of the library is over at once: nothing is shown for it.
  const atWork = method !== null && method !== "record";
  const { plan, error, gone } = usePlan(game.id, atWork, byHand(ended, null) !== null);
  const [choice, setChoice] = useState<RemovalChoice | null>(null);
  const [notGame, setNotGame] = useState(false);
  const [keepRecord, setKeepRecord] = useState(false);
  const [confirming, setConfirming] = useState(false);
  // Said before the last try: it holds its place while the folder is read again.
  const [wasUnsure, setWasUnsure] = useState(false);
  // The game is not whole any more: what is left goes too, or stays without it.
  const leftover = ended?.end === "rest" || ended?.end === "stuck";
  // Deleting again would end in the same window.
  const onlyLinks = leftover && onlyLinksLeft(ended);
  const way = byHand(ended, gone ?? plan);
  // A question that is open is answered first: its buttons do not change under the pointer.
  const over = way === "gone" && !confirming;

  if (atWork) {
    return (
      <DialogContent title={u.workingTitle(game.title)} description={u.background}>
        <DialogBody>
          <p className="flex items-center gap-3 rounded-xl border border-card-border px-4 py-3.5 text-[13px] leading-relaxed text-foreground" aria-live="polite">
            <VantaLoader size={24} className="shrink-0" />
            {method === "own" ? u.ownRunning : u.deleting}
          </p>
        </DialogBody>
      </DialogContent>
    );
  }

  const picked = removalChoice(choice, plan, { refused: error !== null, leftover });
  // While the folder is read, the likely answer holds the place of the real one.
  const likely = plan?.method ?? (isSteamManaged(game) ? "steam" : game.store === "xbox" ? "windows" : "own");
  const folder = plan?.folder ?? game.installDir;
  // The record's own folder tells it, so the line stands there before the plan does.
  const inner = leftover || likely === "steam" || (plan !== null && plan.method !== "folder") ? null : innerFolder(folder);
  // Steam and Xbox keep the size to themselves.
  const measured = likely !== "steam" && likely !== "record" && game.store !== "xbox" && error === null;

  const start = () => {
    const now = gone ?? plan;
    if (now === null) return;
    setConfirming(false);
    setWasUnsure(now.unsure);
    void startUninstall(game, now, keepRecord);
  };
  const reveal = () => void attemptDone(getT().library.notices.folderOpenFailed, () => ipc.library.revealFolder(game.id));
  const openFolder = () => void attemptDone(getT().library.notices.folderOpenFailed, () => ipc.library.openFolder(game.id));

  return (
    <DialogContent title={confirming ? u.confirmTitle : leftover ? <InPlaceOf shown={!over} text={u.leftoverTitle(game.title)} other={u.title(game.title)} /> : u.title(game.title)}>
      {/* The second question lies over the first and keeps its height, so the footer stays where it was; it is in view however far the first was scrolled. So does the word that the folder is gone. With nothing more to see below, the bar is not drawn; it keeps its room. */}
      <DialogBody className={cn("grid", (confirming || over) && "[scrollbar-color:transparent_transparent]!")}>
        <Column reading={plan === null && error === null} className={cn("col-start-1 row-start-1", (confirming || over) && "invisible")}>
          {ended ? (
            // Only links left: they stay on purpose, nothing went wrong.
            <Line tone={ended.end === "kept" || ended.report.left === 0 ? "info" : "warning"}>
              {endText(u, ended.end, ended.report)}
              <StayedNames report={ended.report} />
            </Line>
          ) : null}
          {way !== null ? <Line tone="info">{u.explorerHint}</Line> : null}
          {failure ? <Line tone={failure.declined ? "info" : "error"}>{failure.message}</Line> : null}
          {/* The answers say why the folder is refused; without them it is said here. */}
          {leftover && error !== null ? <Line tone="error">{error}</Line> : null}
          {leftover ? null : <Choices picked={picked} store={game.store} plan={plan} error={error} onPick={setChoice} />}
          {leftover && !onlyLinks && (plan?.unsure ?? wasUnsure) ? <Line tone="warning">{u.how.folderUnsure}</Line> : null}
          {/* Above the long parts: in the smallest window too, no answer is given without having seen it. */}
          <SavesNote game={game} folder={folder} method={likely} alarmed={picked === "disk" && !onlyLinks} />
          {/* Both answers' own options share one place: choosing moves nothing. */}
          {leftover ? null : (
            <div className={cn("grid", INSET)}>
              <div className={cn("col-start-1 row-start-1 min-w-0", picked !== "disk" && "invisible")}>
                {likely === "steam" || likely === "windows" ? (
                  <Line tone="info">{u.leavesBySelf}</Line>
                ) : (
                  <Check checked={keepRecord} onChange={setKeepRecord} label={u.keepRecord} hint={u.keepRecordHint} />
                )}
              </div>
              <div className={cn("col-start-1 row-start-1 min-w-0", picked !== "library" && "invisible")}>
                <Check checked={notGame} onChange={setNotGame} label={u.notGame} hint={u.notGameHint} />
              </div>
            </div>
          )}
          <PlanFacts folder={folder} plan={plan} measured={measured} linksTold={(ended?.report.links ?? 0) > 0} />
          {inner !== null && error === null ? (
            <div className={cn(INSET, picked !== "disk" && "invisible")}>
              <Line tone="warning">{t.library.innerFolder(inner)}</Line>
            </div>
          ) : null}
        </Column>
        {confirming && plan !== null ? (
          <div className="sticky top-0 col-start-1 row-start-1 min-w-0 self-start">
            <p className="text-[13px] leading-relaxed text-foreground tabular-nums">{u.confirmBody(formatCount(plan.files), formatBytes(plan.bytes))}</p>
            <p className="numeric mt-3 rounded-lg border border-hairline bg-canvas px-3 py-2 text-[12px] break-all text-foreground select-text">{plan.folder}</p>
            {keepRecord ? null : <p className="mt-3 text-[12px] leading-relaxed text-muted-foreground">{u.recordToo}</p>}
          </div>
        ) : null}
        {over ? (
          <div role="status" className="sticky top-0 col-start-1 row-start-1 min-w-0 space-y-3 self-start">
            <p className="text-[13px] leading-relaxed text-foreground">{keepRecord ? u.goneKept : u.goneByHand}</p>
            <p className="numeric rounded-lg border border-hairline bg-canvas px-3 py-2 text-[12px] break-all text-foreground select-text">{folder}</p>
            {keepRecord ? null : <p className="text-[12px] leading-relaxed text-muted-foreground">{u.goneNotes}</p>}
          </div>
        ) : null}
      </DialogBody>
      {confirming ? (
        // "Vazgeç" covers the place of the first click: a double click deletes nothing.
        <DialogFooter key="confirm">
          <Button variant="danger" onClick={start}>
            <Trash2 />
            {u.yesDelete}
          </Button>
          <Button className="flex-1" autoFocus onClick={() => setConfirming(false)}>
            {t.common.cancel}
          </Button>
        </DialogFooter>
      ) : over ? (
        <DialogFooter key="gone" className="justify-end">
          <GoneAction keepRecord={keepRecord} onStart={start} />
        </DialogFooter>
      ) : (
        <DialogFooter key="ask" className="justify-end">
          {way === "explorer" ? (
            <Button variant="ghost" className="mr-auto" onClick={reveal}>
              <FolderOpen />
              {u.showInExplorer}
            </Button>
          ) : plan?.method !== "record" ? (
            <Button variant="ghost" className="mr-auto" onClick={openFolder}>
              <FolderOpen />
              {t.library.detail.openFolder}
            </Button>
          ) : null}
          {leftover ? (
            <Button className={cn(onlyLinks && ACTION)} onClick={() => (keepRecord ? closeUninstall() : void forgetGame(game))}>{keepRecord ? u.leave : u.leaveAndForget}</Button>
          ) : (
            <Button variant="ghost" onClick={closeUninstall}>
              {t.common.cancel}
            </Button>
          )}
          {leftover && (onlyLinks || error !== null) ? null : picked === "library" && !leftover ? (
            <Button variant="danger" className={ACTION} onClick={() => void (notGame ? ignoreGame(game) : forgetGame(game))}>
              <Trash2 />
              {t.library.detail.remove}
            </Button>
          ) : (
            <DiskAction plan={plan} leftover={leftover} onStart={start} onAsk={() => setConfirming(true)} />
          )}
        </DialogFooter>
      )}
    </DialogContent>
  );
}

/** What stands under the answers starts where their insides do: their border and padding. Only the answers wear a border. */
const INSET = "px-[17px]";

/** One width for the last button, whatever it says. */
const ACTION = "min-w-48";

/**
 * The first question. What the plan says may need less room than was kept for
 * it: the column gets no lower then, so the buttons stay under the pointer.
 */
function Column({ reading, className, children }: { reading: boolean; className?: string; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const [floor, setFloor] = useState<number>();
  useLayoutEffect(() => {
    // Not `offsetHeight`, which rounds, nor the box on the screen, which opens scaled.
    if (reading && box.current) setFloor(Number.parseFloat(getComputedStyle(box.current).height));
  });
  return (
    <div ref={box} className={cn("min-w-0 space-y-4", className)} style={{ minHeight: reading ? undefined : floor }}>
      {children}
    </div>
  );
}

/** `text`, or `other` in its place: the room `text` needs is kept, so a title of two lines does not become one. */
function InPlaceOf({ shown, text, other }: { shown: boolean; text: string; other: string }) {
  return (
    <span className="grid">
      <span className={cn("col-start-1 row-start-1", !shown && "invisible")}>{text}</span>
      {shown ? null : <span className="col-start-1 row-start-1">{other}</span>}
    </span>
  );
}

/** A press this soon after the button came up was meant for the one that stood there. */
const TOO_SOON_MS = 500;

/** The folder is gone by hand: all that is left is the entry. */
function GoneAction({ keepRecord, onStart }: { keepRecord: boolean; onStart: () => void }) {
  const t = useT().library;
  const shownAt = useRef(0);
  useEffect(() => {
    shownAt.current = performance.now();
  }, []);
  const press = () => {
    if (performance.now() - shownAt.current >= TOO_SOON_MS) onStart();
  };
  if (keepRecord) {
    return (
      <Button className={ACTION} onClick={press}>
        {t.uninstall.leave}
      </Button>
    );
  }
  return (
    <Button variant="danger" className={ACTION} onClick={press}>
      <Trash2 />
      {t.detail.remove}
    </Button>
  );
}

/** What "remove" means this time. Each answer says its consequence in one line. */
function Choices({ picked, store, plan, error, onPick }: { picked: RemovalChoice; store: Store | null; plan: UninstallPlan | null; error: string | null; onPick: (choice: RemovalChoice) => void }) {
  const u = useT().library.uninstall;
  const unavailable = error !== null || plan?.method === "record";
  const unsure = error === null && plan?.unsure === true;
  const options: { id: RemovalChoice; label: string; text: string; disabled: boolean }[] = [
    { id: "disk", label: u.disk, text: error ?? (plan ? howText(u, plan, store) : storeRecordLeftBehind(store) ? u.diskReadingStore(STORE_NAME[store]) : u.diskReading), disabled: unavailable },
    { id: "library", label: u.library, text: u.libraryHint, disabled: false },
  ];
  return (
    <div role="radiogroup" aria-label={u.action} className="grid gap-2">
      {options.map(({ id, label, text, disabled }) => (
        <label
          key={id}
          className={cn(
            "flex min-w-0 items-start gap-3 rounded-xl border px-4 py-3 transition-colors duration-150 has-focus-visible:ring-2 has-focus-visible:ring-ring",
            disabled ? "cursor-not-allowed" : "cursor-pointer",
            picked === id ? "border-brand" : cn("border-card-border", !disabled && "hover:border-hairline-strong"),
          )}
        >
          <input
            type="radio"
            name="uninstall-choice"
            checked={picked === id}
            disabled={disabled}
            onChange={() => onPick(id)}
            className="mt-0.5 size-4 shrink-0 accent-brand-control outline-none"
          />
          <span className="min-w-0">
            <span className={cn("block text-[13px] font-medium", disabled ? "text-muted-foreground" : "text-foreground")}>{label}</span>
            <span className="mt-0.5 grid text-[12px] leading-relaxed break-words text-muted-foreground">
              <span className={cn("col-start-1 row-start-1 min-w-0", id === "disk" && unsure && "text-foreground")}>
                {id === "disk" && unsure ? <TriangleAlert className="mr-1.5 mb-0.5 inline size-3.5 text-warning" aria-hidden /> : null}
                {text}
              </span>
              {/* The store is known before the plan is: its longer sentence has its place from the start. */}
              {id === "disk" && storeRecordLeftBehind(store) ? (
                <span aria-hidden className="invisible col-start-1 row-start-1">
                  {u.how.folderStore(STORE_NAME[store])}
                </span>
              ) : null}
            </span>
          </span>
        </label>
      ))}
    </div>
  );
}

function Check({ checked, onChange, label, hint }: { checked: boolean; onChange: (checked: boolean) => void; label: string; hint: string }) {
  return (
    <label className="flex cursor-pointer items-start gap-3 text-[13px] leading-relaxed text-foreground">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} className="mt-0.5 size-4 shrink-0 accent-brand-control" />
      <span>
        {label}
        <span className="block text-[12px] text-muted-foreground">{hint}</span>
      </span>
    </label>
  );
}

type Texts = ReturnType<typeof getT>["library"]["uninstall"];

function endText(u: Texts, end: UninstallEnd, report: UninstallReport): string {
  if (end === "kept") return u.kept;
  return end === "rest" && report.left > 0 ? u.rest : whyStayed(report);
}

/** The first of the files that could not be deleted. */
function StayedNames({ report: { left, leftNames } }: { report: UninstallReport }) {
  const u = useT().library.uninstall;
  if (leftNames.length === 0) return null;
  const more = left - leftNames.length;
  return <span className="mt-1 block [overflow-wrap:anywhere] text-muted-foreground select-text">{u.stayedNames(leftNames.join(", "), more > 0 ? formatCount(more) : null)}</span>;
}

function howText(u: Texts, { method, uninstaller, unsure }: UninstallPlan, store: Store | null): string {
  if (unsure) return u.how.folderUnsure;
  const lists = storeStillLists(store, method);
  if (lists !== null) return u.how.folderStore(STORE_NAME[lists]);
  return method === "own" ? u.how.own(uninstaller) : u.how[method];
}

/** The one step that fits the way this game goes. Only deleting asks again. */
function DiskAction({ plan, leftover, onStart, onAsk }: { plan: UninstallPlan | null; leftover: boolean; onStart: () => void; onAsk: () => void }) {
  const t = useT().library;
  const u = t.uninstall;
  if (plan === null) {
    return (
      <Button className={ACTION} disabled>
        <VantaLoader size={16} tone="mono" />
        {u.reading}
      </Button>
    );
  }
  switch (plan.method) {
    case "steam":
      return (
        <Button variant="primary" className={ACTION} onClick={onStart}>
          <ExternalLink />
          {u.openSteam}
        </Button>
      );
    case "own":
      return (
        <Button variant="primary" className={ACTION} onClick={onStart}>
          <AppWindow />
          {u.openOwn}
        </Button>
      );
    case "windows":
      return (
        <Button variant="primary" className={ACTION} onClick={onStart}>
          <ExternalLink />
          {u.openWindows}
        </Button>
      );
    case "folder":
      return (
        <Button variant="danger" className={ACTION} onClick={onAsk}>
          <Trash2 />
          {leftover ? u.deleteRest : u.deleteFolder}
        </Button>
      );
    case "record":
      return (
        <Button variant="danger" className={ACTION} onClick={onStart}>
          <Trash2 />
          {t.detail.remove}
        </Button>
      );
  }
}

/**
 * The folder as it is now: where, how much and what is in it. One size before
 * and after that is read; a long list (a folder that may hold more than the
 * game is named in full) scrolls in its place. `linksTold`: said above already.
 */
function PlanFacts({ folder, plan, measured, linksTold }: { folder: string; plan: UninstallPlan | null; measured: boolean; linksTold: boolean }) {
  const u = useT().library.uninstall;
  return (
    <dl className={cn("grid gap-x-6 gap-y-3", INSET, measured && "grid-cols-[minmax(0,1fr)_auto]")}>
      <Fact term={u.folder}>
        <span className="block break-all select-text">{folder}</span>
      </Fact>
      {measured ? (
        <>
          {/* Another number is as wide: the path beside it does not wrap anew. */}
          <Fact term={u.size} className="min-w-24 text-right">
            {plan ? formatBytes(plan.bytes) : <span className="font-sans text-muted-foreground">{u.measuring}</span>}
          </Fact>
          <Fact term={plan ? u.contents(formatCount(plan.files)) : u.contentsTerm} className="col-span-full">
            <span className="block h-[3lh] overflow-y-auto text-[12px] break-words text-muted-foreground">
              {plan?.contents.join(" · ")}
              {plan && plan.moreContents > 0 ? <span className="font-sans"> {u.more(plan.moreContents)}</span> : null}
              {plan && plan.links > 0 && !linksTold ? <span className="block font-sans">{u.links(plan.links)}</span> : null}
            </span>
          </Fact>
        </>
      ) : null}
    </dl>
  );
}

/**
 * Where the saves are and whether they are backed up, whatever is picked: a
 * game that leaves the library is not backed up any more either. A plain line;
 * where it can warn or offer a backup it has the room of that box from the
 * start, so neither the answer picked nor a backup made here moves anything.
 */
function SavesNote({ game, folder, method, alarmed }: { game: UninstallTarget; folder: string; method: UninstallMethod; alarmed: boolean }) {
  const u = useT().library.uninstall;
  const known = useCloud((s) => s.games !== null);
  const saves = useCloud((s) => s.games?.find((g) => g.gameId === game.id) ?? null);
  const connected = useCloud((s) => s.status?.connected === true);
  const job = useCloud((s) => s.jobs[game.id]);
  useEffect(() => {
    if (useCloud.getState().games === null) loadCloudGames();
  }, []);

  // Not read yet: a game nothing is known of says the same, and holds the place.
  const advice = saveAdvice(saves, folder, method);
  const canBackUp = connected && saves !== null && !saves.ignored && (advice === "insideUnsaved" || advice === "unsaved");
  // Decided once, when the dialog opens.
  const [boxed] = useState(!known || advice === "insideUnsaved" || canBackUp);
  if (advice === null) return null;
  const warns = alarmed && advice === "insideUnsaved";
  const backingUp = job !== undefined && isActivePhase(job.phase);
  return (
    <div className={cn("flex items-center gap-4 rounded-xl border px-4", boxed ? "min-h-[66px] py-3" : "min-h-10", warns ? "border-warning/40 bg-warning/10" : "border-transparent", !known && "invisible")}>
      <p className={cn("min-w-0 flex-1 text-[12px] leading-relaxed", warns ? "text-foreground" : "text-muted-foreground")}>{u.saves[advice]}</p>
      {canBackUp ? (
        <Button size="sm" disabled={backingUp} onClick={() => void backupGame({ gameId: game.id, title: game.title })}>
          {backingUp ? <VantaLoader size={16} tone="mono" /> : <CloudUpload />}
          {u.backUpFirst}
        </Button>
      ) : null}
    </div>
  );
}

const LINE = {
  info: { icon: Info, text: "text-muted-foreground" },
  warning: { icon: TriangleAlert, text: "text-foreground" },
  error: { icon: CircleAlert, text: "text-destructive" },
} as const;

function Line({ tone, children }: { tone: keyof typeof LINE; children: ReactNode }) {
  const { icon: Icon, text } = LINE[tone];
  return (
    <p role={tone === "error" ? "alert" : undefined} className={cn("flex items-start gap-2 text-[12px] leading-relaxed tabular-nums", text)}>
      <Icon className={cn("mt-px size-3.5 shrink-0", tone === "warning" && "text-warning")} aria-hidden />
      <span className="min-w-0 break-words">{children}</span>
    </p>
  );
}
