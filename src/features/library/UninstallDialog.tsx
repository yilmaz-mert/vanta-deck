import { AppWindow, ArrowLeft, CircleAlert, CircleCheck, CloudUpload, Download, ExternalLink, File, Film, FolderOpen, FolderX, Gamepad2, HardDriveDownload, Info, LibraryBig, Link2, ListX, RotateCw, Trash2, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { backupGame, loadCloudGames, useCloud } from "@/app/cloud";
import { attemptDone, formatBytes, useLibrary } from "@/app/library";
import { refreshCompleted, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { agreeSetups, closeUninstall, deleteSetups, forgetGame, startUninstall, type UninstallTarget, useUninstall } from "@/app/uninstall";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { GameCover } from "@/components/game/GameCover";
import { Button } from "@/components/ui/button";
import { AllNames, DeleteLabel, DeleteList, DeleteNote, DeleteRow, KeepFiles, KeptLine } from "@/components/ui/delete-parts";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Figure } from "@/components/ui/figure";
import { setupsOf } from "@/features/torrent/library-game";
import { formatCount, getT, useT } from "@/i18n";
import { isActivePhase } from "@/lib/cloud-sync";
import { formatPercent } from "@/lib/format";
import { STORE_NAME } from "@/lib/stores";
import { type CompletedDownload, errorMessage, ipc, type UninstallPlan, type UninstallWait } from "@/lib/tauri";
import { planOnReturn, removalView, sameWait, saveAdvice, whatStayed } from "@/lib/uninstall-rules";
import { cn } from "@/lib/utils";
import { innerFolder, isSteamManaged, storeStillLists } from "./move-rules";

/**
 * The one place a game is deleted: its folder, the setup files it was
 * installed from, or only its place in the library. What goes is ticked with
 * its size; the button says how much is freed. How the game leaves is read
 * first (`library::uninstall` in Rust): Steam, its own uninstaller or Windows
 * does it, and only a folder nobody else is responsible for is deleted here,
 * after a second question. What only has to end first (a backup, a program
 * still open) is waited for. Closing the dialog does not stop the work
 * (`app/uninstall` follows it).
 */
export function UninstallDialog() {
  const target = useUninstall((s) => s.target);
  return (
    <Dialog open={target !== null} onOpenChange={(open) => (open ? undefined : closeUninstall())}>
      {target ? <Removal key={target.id} game={target} /> : null}
    </Dialog>
  );
}

// ── What is read ──────────────────────────────────────────────────────────

/** `stale`: from before the try that runs or just ended; read again, its numbers and buttons wait. */
type PlanRead = { plan: UninstallPlan | null; error: string | null; stale: boolean };

const LOOK_AGAIN_MS = 1200;

/**
 * The plan of this game, read again after every try: what is on the disk may
 * be new. While it waits for something a light look asks whether that is over.
 * Files that stayed, and what Rust refused, the user may settle outside: read
 * again when the window gets the focus back.
 */
function usePlan(gameId: string, working: boolean): PlanRead {
  const [read, setRead] = useState<PlanRead>({ plan: null, error: null, stale: true });
  useEffect(() => {
    setRead((shown) => ({ ...shown, stale: true }));
    if (working) return;
    // Only the answer to the newest question counts, and none after this effect.
    let newest = 0;
    let refused = false;
    // The first answer after a try replaces the plan from before it, whoever asked.
    let answered = false;
    let timer: number | undefined;
    const ask = (measured: boolean, then: (plan: UninstallPlan) => void, failed: (e: unknown) => void) => {
      window.clearTimeout(timer);
      newest += 1;
      const mine = newest;
      ipc.library.uninstallPlan(gameId, measured).then(
        (plan) => (mine === newest ? then(plan) : undefined),
        (e: unknown) => (mine === newest ? failed(e) : undefined),
      );
    };
    const wait = (on: UninstallWait | null) => {
      if (on === null) return;
      timer = window.setTimeout(
        () =>
          ask(
            false,
            (now) => (sameWait(on, now.waitsFor) ? wait(on) : look()),
            look,
          ),
        LOOK_AGAIN_MS,
      );
    };
    const look = () =>
      ask(
        true,
        (plan) => {
          refused = false;
          const again = answered;
          answered = true;
          setRead((shown) => ({ plan: again ? planOnReturn(shown.plan, plan) : plan, error: null, stale: false }));
          // What it waits for says why the last try did not start.
          if (plan.waitsFor !== null) useUninstall.setState({ failure: null });
          wait(plan.waitsFor);
        },
        (e) => {
          refused = true;
          setRead((shown) => ({ ...shown, error: errorMessage(e), stale: false }));
        },
      );
    const onFocus = () => {
      const { ended, failure } = useUninstall.getState();
      if (refused || ended !== null || failure !== null) look();
    };
    look();
    window.addEventListener("focus", onFocus);
    return () => {
      newest = -1;
      window.clearTimeout(timer);
      window.removeEventListener("focus", onFocus);
    };
  }, [gameId, working]);
  return read;
}

/** The finished downloads this game was installed from, while their files are still there. */
function useSetups(game: UninstallTarget): CompletedDownload[] {
  const completed = useTorrents((s) => s.completed);
  const rows = useTorrents((s) => s.rows);
  const games = useLibrary((s) => s.games);
  useEffect(() => refreshCompleted(), []);
  return setupsOf(game, completed ?? [], rows ?? [], games);
}

/** So long the buttons wait for the list of saves; then the dialog goes on as if none were known. */
const SAVES_WAIT_MS = 4000;

function useSaves(game: UninstallTarget, plan: UninstallPlan | null) {
  const saves = useCloud((s) => s.games?.find((g) => g.gameId === game.id) ?? null);
  const read = useCloud((s) => s.games !== null);
  const connected = useCloud((s) => s.status?.connected === true);
  const job = useCloud((s) => s.jobs[game.id]);
  const [late, setLate] = useState(false);
  useEffect(() => {
    if (useCloud.getState().games === null) loadCloudGames();
    const timer = window.setTimeout(() => setLate(true), SAVES_WAIT_MS);
    return () => window.clearTimeout(timer);
  }, []);
  const known = read || late;
  return {
    /** Until then nothing is said of them, and nothing can be deleted. */
    known,
    advice: known ? saveAdvice(saves, plan?.folder ?? game.installDir, plan?.method ?? "folder") : null,
    canBackUp: connected && saves !== null && !saves.ignored,
    backingUp: job !== undefined && isActivePhase(job.phase),
    progress: job?.progress ?? null,
  };
}
type Saves = ReturnType<typeof useSaves>;

// ── The dialog ────────────────────────────────────────────────────────────

/** `sure`: the second question; `list`: only out of the library. */
type Step = "ask" | "sure" | "list";
type Uninstall = ReturnType<typeof useUninstall.getState>;
type Ended = NonNullable<Uninstall["ended"]>;

/** What every view of the dialog gets. */
interface ViewProps {
  game: UninstallTarget;
  plan: UninstallPlan | null;
  error: string | null;
  failure: Uninstall["failure"];
  /** The plan can be acted on. */
  settled: boolean;
  setups: CompletedDownload[];
  saves: Saves;
  /** What held the folder while the dialog was open: its note stays when it lets go. */
  was: UninstallWait | null;
  /** What is being deleted right now. */
  working: Uninstall["working"];
  step: Step;
  onStep: (step: Step) => void;
  /** Starts the removal the plan describes. */
  onStart: (setups?: readonly CompletedDownload[]) => void;
}

function Removal({ game }: { game: UninstallTarget }) {
  const working = useUninstall((s) => (s.working?.gameId === game.id ? s.working : null));
  const ended = useUninstall((s) => (s.ended?.gameId === game.id ? s.ended : null));
  const failure = useUninstall((s) => (s.failure?.gameId === game.id ? s.failure : null));
  const { plan, error, stale } = usePlan(game.id, working !== null);
  const setups = useSetups(game);
  const saves = useSaves(game, plan);
  const [step, setStep] = useState<Step>("ask");
  const was = useRef<UninstallWait | null>(null);
  if (plan?.waitsFor) was.current = plan.waitsFor;

  // While the way is read, the likely one holds its place. After a try the last plan may name a way that is over.
  const likely = isSteamManaged(game) ? "steam" : game.store === "xbox" ? "windows" : "folder";
  const method = error !== null ? null : working !== null ? working.method : stale && ended !== null ? null : (plan?.method ?? likely);
  const now = removalView(method, error !== null && ended?.end === "kept" ? null : ended);
  // A question that is open is answered first: its buttons do not change under the pointer.
  const asked = useRef(now);
  if (step === "ask") asked.current = now;
  const view = step === "ask" ? now : asked.current;

  const props: ViewProps = {
    game,
    plan,
    error,
    failure,
    settled: plan !== null && !stale && error === null,
    setups,
    saves,
    was: was.current,
    // Only taking the entry out of the library is over at once: nothing is shown for it.
    working: working?.method === "record" ? null : working,
    step,
    onStep: setStep,
    onStart: (withSetups = []) => {
      if (plan === null) return;
      setStep("ask");
      void startUninstall(game, plan, withSetups);
    },
  };
  switch (view) {
    case "ask":
      return <Ask {...props} ended={ended} />;
    case "others":
      return <ByOthers {...props} way={method === "steam" || method === "windows" ? method : (plan?.method === "steam" || plan?.method === "windows") ? plan.method : "own"} kept={ended?.end === "kept"} />;
    case "stuck":
      return ended ? <Stuck {...props} ended={ended} /> : null;
    case "rest":
      return <Leftovers {...props} />;
    case "links":
      return ended ? <OnlyLinks {...props} links={ended.report.links} /> : null;
    case "missing":
      return <Missing {...props} agreed={ended?.setups ?? []} />;
  }
}

const openFolder = (game: UninstallTarget) => void attemptDone(getT().library.notices.folderOpenFailed, () => ipc.library.openFolder(game.id));
const reveal = (game: UninstallTarget) => void attemptDone(getT().library.notices.folderOpenFailed, () => ipc.library.revealFolder(game.id));
const openSetups = (setups: readonly CompletedDownload[]) => {
  const first = setups[0];
  if (first) void attemptDone(getT().library.notices.folderOpenFailed, () => ipc.torrents.openCompletedFolder(first.id));
};
const sizeOf = (setups: readonly CompletedDownload[]) => setups.reduce((sum, item) => sum + item.totalBytes, 0);
const filesOf = (setups: readonly CompletedDownload[]) => setups.reduce((sum, item) => sum + item.fileCount, 0);

const WARNS = <TriangleAlert className="text-warning" />;
const FAILED = <CircleAlert className="text-destructive" />;
const TELLS = <Info className="text-muted-foreground" />;
/** What the last try says when it did not go through: another title when the drive went away, perhaps in the middle of it. */
function Failure({ failure, title, mark = FAILED }: { failure: Uninstall["failure"]; title: string; mark?: ReactNode }) {
  const r = useT().remove;
  return failure ? (
    <DeleteNote mark={mark} title={failure.partly ? r.notFinished : title}>
      {failure.message}
    </DeleteNote>
  ) : null;
}

/** Why Rust refuses the plan, unless the last try has just said the same. */
function Refused({ error, failure }: Pick<ViewProps, "error" | "failure">) {
  return error !== null && error !== failure?.message ? <DeleteNote tone="warning" mark={WARNS} title={error} /> : null;
}

const OVER = <CircleCheck className="text-foreground" />;

/** `body` with, laid over it, what a later step shows. The first keeps its room, so the buttons stay where they are. */
function Layers({ body, over }: { body: ReactNode; over: ReactNode }) {
  return (
    <DialogBody>
      <div className="grid">
        <div inert={over !== null} className={cn("col-start-1 row-start-1 min-w-0 space-y-3", over !== null && "invisible")}>
          {body}
        </div>
        {over !== null ? (
          <div className="col-start-1 row-start-1 min-w-0 space-y-3" aria-live="polite">
            {over}
          </div>
        ) : null}
      </div>
    </DialogBody>
  );
}

function Cover({ game }: { game: UninstallTarget }) {
  return <GameCover game={game} eager className="w-14 shrink-0 rounded-lg border border-card-border" />;
}

/** The dialog of one view, and in its place the question whether only the entry goes. */
function Frame({ game, plan, setups, step, onStep, title, text, body, over = null, footer }: ViewProps & { title: string; text: string; body: ReactNode; over?: ReactNode; footer: ReactNode }) {
  const r = useT().remove;
  const list = step === "list";
  return (
    <DialogContent resizes art={<Cover game={game} />} title={list ? r.list.title : title} description={list ? r.list.text(game.title) : text}>
      <Layers
        body={body}
        over={
          list ? (
            <DeleteList label={r.list.title}>
              <DeleteRow icon={FolderOpen} title={r.list.files} path={plan?.folder ?? game.installDir} size={plan && plan.bytes > 0 ? formatBytes(plan.bytes) : undefined} />
              {setups.length > 0 ? <DeleteRow icon={HardDriveDownload} title={r.list.setups} note={r.list.setupsNote} size={formatBytes(sizeOf(setups))} /> : null}
              <DeleteRow icon={LibraryBig} title={r.list.kept} note={r.list.keptNote} />
            </DeleteList>
          ) : (
            over
          )
        }
      />
      {list ? (
        <DialogFooter key="list">
          <Button variant="ghost" className="mr-auto" autoFocus onClick={() => onStep("ask")}>
            <ArrowLeft />
            {r.back}
          </Button>
          <Button onClick={() => void forgetGame(game, true)}>
            <ListX />
            {r.list.yes}
          </Button>
        </DialogFooter>
      ) : (
        footer
      )}
    </DialogContent>
  );
}

/** "Vazgeç" covers the place of the first click: a double click deletes nothing. */
function SureFooter({ label, disabled = false, onYes, onNo }: { label: string; disabled?: boolean; onYes: () => void; onNo: () => void }) {
  const t = useT();
  return (
    <DialogFooter key="sure">
      <Button variant="danger" disabled={disabled} onClick={onYes}>
        <DeleteLabel icon={<Trash2 />} text={label} />
      </Button>
      <Button className="flex-1" autoFocus onClick={onNo}>
        {t.common.cancel}
      </Button>
    </DialogFooter>
  );
}

function CloseFooter() {
  const t = useT();
  return (
    <DialogFooter key="working" className="justify-end">
      <Button onClick={closeUninstall}>{t.common.close}</Button>
    </DialogFooter>
  );
}

// ── Vanta deletes the folder ──────────────────────────────────────────────

function Ask(props: ViewProps & { ended: Ended | null }) {
  const { game, plan, error, failure, settled, setups, saves, working, step, onStep, onStart, ended } = props;
  const t = useT();
  const r = t.remove;
  // Only the boxes the user touched: what the others say may still change with the plan.
  const [picked, setPicked] = useState<{ game?: boolean; setups?: boolean }>(() => (working ? { game: true, setups: working.setups.length > 0 } : {}));
  const wiping = useUninstall((s) => s.wiping);

  // In a folder that may hold more than the game nothing is ticked beforehand; ticking the game then ticks its setup files.
  const sureOf = error === null && plan?.unsure !== true;
  const choice = { game: error === null && (picked.game ?? sureOf), setups: picked.setups ?? sureOf };
  const goes = choice.setups ? setups : [];
  const onlySetups = !choice.game && goes.length > 0;
  const bytes = (choice.game ? (plan?.bytes ?? 0) : 0) + sizeOf(goes);
  const reading = error === null && (!settled || !saves.known);
  const waits = choice.game && (plan?.waitsFor != null || saves.backingUp);
  const ready = !reading && !waits && wiping === null && (choice.game || goes.length > 0);
  const folder = plan?.folder ?? game.installDir;
  const shown = working ? "working" : step;
  const untouched = ended?.end === "untouched" ? ended.report : null;
  const kept = saves.advice === "saved" || saves.advice === "unsaved" ? r.kept : r.keptShort;

  const body = (
    <>
      <DeleteList ticks label={r.whatLabel}>
        <DeleteRow
          icon={Gamepad2}
          title={r.game}
          path={folder}
          size={error !== null ? undefined : settled && plan ? formatBytes(plan.bytes) : <span className="font-sans text-muted-foreground">{r.measuring}</span>}
          checked={choice.game}
          disabled={error !== null}
          onChange={(on) => setPicked({ ...(on ? { setups: true } : {}), ...picked, game: on })}
          open={{ label: r.openGameFolder, run: () => openFolder(game) }}
        />
        {setups.length > 0 ? (
          <DeleteRow
            icon={HardDriveDownload}
            title={r.setups}
            note={r.setupsNote}
            size={formatBytes(sizeOf(setups))}
            checked={choice.setups}
            onChange={(on) => {
              setPicked({ ...picked, setups: on });
              agreeSetups(on ? setups : []);
            }}
            open={{ label: r.openSetupFolder, run: () => openSetups(setups) }}
          />
        ) : null}
      </DeleteList>
      <Refused error={error} failure={failure} />
      {failure ? (
        <Failure failure={failure} title={r.nothingGone} />
      ) : untouched ? (
        <DeleteNote
          mark={FAILED}
          title={r.nothingGone}
          action={
            <Button size="sm" onClick={() => reveal(game)}>
              <FolderOpen />
              {r.showInExplorer}
            </Button>
          }
        >
          {untouched.held > 0 ? `${r.why.held}. ${r.why.heldNote}` : `${r.why.refused}. ${r.why.refusedNote}`}
        </DeleteNote>
      ) : null}
      {/* All of it is about the game's folder: it keeps its room while only the setup files go. */}
      <div inert={onlySetups} className={cn("space-y-3 empty:hidden", onlySetups && "invisible")}>
        {plan?.unsure && error === null ? (
          <DeleteNote tone="warning" mark={WARNS} title={r.unsure}>
            <AllNames names={plan.contents} />
          </DeleteNote>
        ) : null}
        {error === null ? <WaitNote {...props} /> : null}
        {error === null ? <SavesNote {...props} /> : null}
        {error === null ? <AboutFolder {...props} /> : null}
      </div>
      <div className="pt-1">
        <KeptLine>{onlySetups ? r.keptGame : kept}</KeptLine>
        <KeepFiles onClick={() => onStep("list")}>{r.listOnly}</KeepFiles>
      </div>
    </>
  );

  // At work it is what was agreed to, also when the dialog was opened again since.
  const going = working ?? { bytes: plan?.bytes ?? 0, setups: goes };
  const over =
    shown === "sure" || shown === "working" ? (
      <>
        <DeleteList label={r.whatLabel}>
          <DeleteRow icon={Gamepad2} mark={working ? <VantaLoader size={16} /> : undefined} title={r.game} path={folder} size={formatBytes(going.bytes)} />
          {going.setups.length > 0 ? (
            <DeleteRow icon={HardDriveDownload} title={r.setups} note={r.sure.files(formatCount(filesOf(going.setups)), filesOf(going.setups))} size={formatBytes(sizeOf(going.setups))} />
          ) : null}
        </DeleteList>
        {plan?.unsure ? (
          <DeleteNote tone="warning" mark={WARNS} title={r.unsureSure}>
            <AllNames names={plan.contents} />
          </DeleteNote>
        ) : null}
        {saves.advice === "insideUnsaved" ? <DeleteNote tone="warning" mark={WARNS} title={r.saves.riskSure} /> : null}
        <div className="pt-1">
          <KeptLine>{kept}</KeptLine>
        </div>
      </>
    ) : null;

  return (
    <Frame
      {...props}
      title={shown === "sure" ? r.sure.title : shown === "working" ? r.working(game.title) : onlySetups ? r.setupsOnlyTitle : r.title(game.title)}
      text={shown === "sure" ? r.sure.text(game.title) : shown === "working" ? r.workingNote : r.forGood}
      body={body}
      over={over}
      footer={
        shown === "sure" ? (
          <SureFooter label={r.sure.yes(formatBytes(bytes))} disabled={!ready} onYes={() => onStart(goes)} onNo={() => onStep("ask")} />
        ) : shown === "working" ? (
          <CloseFooter />
        ) : (
          <DialogFooter key="ask" className="justify-end">
            <Button variant="ghost" onClick={closeUninstall}>
              {t.common.cancel}
            </Button>
            <Button variant="danger" disabled={!ready} onClick={() => (onlySetups ? void deleteSetups(game, goes) : onStep("sure"))}>
              <DeleteLabel
                icon={reading || wiping === game.id ? <VantaLoader size={16} tone="mono" /> : <Trash2 />}
                text={reading ? r.reading : bytes === 0 ? r.del : (choice.game ? r.delAsk : r.delSize)(formatBytes(bytes))}
                widest={[r.delAsk("888,8 GB")]}
              />
            </Button>
          </DialogFooter>
        )
      }
    />
  );
}

// ── What stands in the way, and what is worth knowing ─────────────────────

/** What has to end first, and once it did, that it is over. */
function WaitNote({ plan, saves, was }: Pick<ViewProps, "plan" | "saves" | "was">) {
  const h = useT().remove.held;
  const navigate = useUiStore((s) => s.navigate);
  const on = plan?.waitsFor ?? null;
  const busy = <VantaLoader size={16} />;
  if (saves.backingUp || on?.kind === "saves") {
    return (
      <DeleteNote
        mark={busy}
        title={saves.backingUp ? h.backup : h.saves}
        action={saves.backingUp && saves.progress !== null ? <span className="numeric shrink-0 text-[13px] text-foreground"><Figure>{formatPercent(saves.progress)}</Figure></span> : undefined}
      >
        {h.backupNote}
      </DeleteNote>
    );
  }
  if (on === null) {
    // Its saves are safe now: the note about them says it.
    if (was === null || (was.kind === "saves" && saves.advice === "insideSaved")) return null;
    return (
      <DeleteNote tall={was.kind === "program"} mark={OVER} title={was.kind === "program" ? h.programDone(was.name) : was.kind === "saves" ? h.backupDone : h.otherDone}>
        {h.ready}
      </DeleteNote>
    );
  }
  switch (on.kind) {
    case "program":
      return (
        <DeleteNote tall mark={<AppWindow className="text-foreground" />} title={h.program(on.name)}>
          {h.programNote}
          <br />
          {h.programHelp}
        </DeleteNote>
      );
    case "install":
      return (
        <DeleteNote mark={busy} title={h.install}>
          {h.backupNote}
        </DeleteNote>
      );
    case "watching":
      return (
        <DeleteNote mark={<Film className="text-foreground" />} title={h.watching}>
          {h.watchingNote}
        </DeleteNote>
      );
    default:
      return (
        <DeleteNote
          mark={<Download className="text-foreground" />}
          title={h[on.kind]}
          action={
            <Button
              size="sm"
              onClick={() => {
                closeUninstall();
                navigate("downloads");
              }}
            >
              {h.openDownloads}
            </Button>
          }
        >
          {on.kind === "sharing" ? h.sharingNote : h.downloadNote}
        </DeleteNote>
      );
  }
}

/** The saves in the folder: they go with it. Not while Vanta works with them (`WaitNote`). */
function SavesNote({ game, plan, saves }: Pick<ViewProps, "game" | "plan" | "saves">) {
  const s = useT().remove.saves;
  if (saves.backingUp || plan?.waitsFor?.kind === "saves") return null;
  switch (saves.advice) {
    case "insideUnsaved":
      return (
        <DeleteNote
          tone="warning"
          mark={WARNS}
          title={s.risk}
          action={
            saves.canBackUp ? (
              <Button size="sm" variant="primary" onClick={() => void backupGame({ gameId: game.id, title: game.title })}>
                <CloudUpload />
                {s.backUp}
              </Button>
            ) : (
              <Button size="sm" onClick={() => openFolder(game)}>
                <FolderOpen />
                {s.openFolder}
              </Button>
            )
          }
        >
          {saves.canBackUp ? s.riskNote : s.riskOffline}
        </DeleteNote>
      );
    case "insideSaved":
      return (
        <DeleteNote mark={OVER} title={s.safe}>
          {s.safeNote}
        </DeleteNote>
      );
    case "unknown":
      return (
        <DeleteNote mark={TELLS} title={s.unknown}>
          {s.unknownNote}
        </DeleteNote>
      );
    default:
      return null;
  }
}

/** Who goes on listing the game, whether the folder is all of it, and links that stay. */
function AboutFolder({ game, plan }: Pick<ViewProps, "game" | "plan">) {
  const r = useT().remove;
  if (plan === null) return null;
  const store = storeStillLists(game.store, plan.method);
  const part = innerFolder(plan.folder);
  return (
    <>
      {store !== null ? (
        <DeleteNote mark={TELLS} title={r.storeLists(STORE_NAME[store])}>
          {r.storeListsNote(STORE_NAME[store])}
        </DeleteNote>
      ) : null}
      {part !== null ? (
        <DeleteNote mark={TELLS} title={r.partTitle(part)}>
          {r.partNote}
        </DeleteNote>
      ) : null}
      {plan.links > 0 ? (
        <DeleteNote mark={<Link2 className="text-muted-foreground" />} title={r.links(plan.links)}>
          {r.linksNote}
        </DeleteNote>
      ) : null}
    </>
  );
}

// ── Somebody else does it: Steam, the game's own uninstaller, Windows ─────

function ByOthers(props: ViewProps & { way: "steam" | "own" | "windows"; kept: boolean }) {
  const { game, failure, settled, setups, saves, plan, working, onStep, onStart, way, kept } = props;
  const t = useT();
  const r = t.remove;
  const w = r.others[way];
  const [ticked, setWithSetups] = useState(() => working === null || working.setups.length > 0);
  const withSetups = working ? working.setups.length > 0 : ticked;
  // Only its own uninstaller tells when the game is gone; until then its setup files stay.
  const offered = way === "own" ? setups : [];
  const Icon = way === "own" ? AppWindow : ExternalLink;
  return (
    <Frame
      {...props}
      title={w.title(game.title)}
      text={w.text}
      body={
        <>
          <DeleteList label={w.text}>
            <DeleteRow icon={AppWindow} title={w.opens} note={w.opensNote} />
            <DeleteRow icon={LibraryBig} title={w.leaves} note={w.leavesNote} />
          </DeleteList>
          {offered.length > 0 ? (
            <DeleteList ticks label={r.whatLabel}>
              <DeleteRow
                icon={HardDriveDownload}
                title={r.setupsToo}
                note={r.setupsNote}
                size={formatBytes(sizeOf(offered))}
                checked={withSetups}
                disabled={working !== null}
                onChange={(on) => {
                  setWithSetups(on);
                  agreeSetups(on ? offered : []);
                }}
                open={{ label: r.openSetupFolder, run: () => openSetups(offered) }}
              />
            </DeleteList>
          ) : null}
          {working ? (
            <DeleteNote mark={<VantaLoader size={16} />} title={r.others.working}>
              {r.others.workingNote}
            </DeleteNote>
          ) : failure ? (
            <Failure failure={failure} title={r.others.notStarted} mark={failure.declined ? TELLS : FAILED} />
          ) : kept ? (
            <DeleteNote mark={TELLS} title={r.others.kept}>
              {r.others.keptNote}
            </DeleteNote>
          ) : null}
          {working ? null : <WaitNote {...props} />}
          {!working && saves.advice === "insideUnsaved" ? <SavesNote {...props} /> : null}
          <KeepFiles disabled={working !== null} onClick={() => onStep("list")}>
            {r.listOnly}
          </KeepFiles>
        </>
      }
      footer={
        <DialogFooter key="ask" className="justify-end">
          <Button variant="ghost" onClick={closeUninstall}>
            {working ? t.common.close : t.common.cancel}
          </Button>
          {/* While the saves are not safe yet, backing them up is the one filled button. */}
          <Button variant={saves.advice === "insideUnsaved" && saves.canBackUp && working === null ? "secondary" : "primary"} disabled={!settled || working !== null || plan?.waitsFor != null || saves.backingUp} onClick={() => onStart(withSetups ? offered : [])}>
            <Icon />
            {w.open}
          </Button>
        </DialogFooter>
      }
    />
  );
}

// ── After a try ───────────────────────────────────────────────────────────

/** Rows for the files that stayed; the rest is only counted. */
const NAMED = 3;

function Stuck(props: ViewProps & { ended: Ended }) {
  const { game, plan, error, failure, settled, saves, onStart, ended } = props;
  const r = useT().remove;
  const { left, leftNames, links } = ended.report;
  const names = leftNames.slice(0, NAMED);
  const cut = (path: string) => path.lastIndexOf("\\");
  return (
    <Frame
      {...props}
      title={r.rest.title(formatCount(left), left)}
      text={ended.freed > 0 ? r.rest.text(game.title, formatBytes(ended.freed)) : r.rest.textPlain(game.title)}
      body={
        <>
          <DeleteList label={r.rest.label}>
            {names.map((path) => (
              <DeleteRow key={path} icon={File} title={path.slice(cut(path) + 1)} path={cut(path) > 0 ? path.slice(0, cut(path)) : (plan?.folder ?? game.installDir)} />
            ))}
            {left > names.length ? <DeleteRow title={<span className="ml-7 font-normal text-muted-foreground">{names.length > 0 ? r.more(formatCount(left - names.length)) : r.sure.files(formatCount(left), left)}</span>} /> : null}
          </DeleteList>
          <Refused error={error} failure={failure} />
          <Failure failure={failure} title={r.nothingNow} />
          {whatStayed(ended.report).map(({ why }) =>
            why === "links" ? (
              <DeleteNote key={why} mark={<Link2 className="text-muted-foreground" />} title={r.links(links)}>
                {r.linksNote}
              </DeleteNote>
            ) : (
              <DeleteNote key={why} tall mark={<AppWindow className="text-foreground" />} title={r.why[why]}>
                {why === "held" ? r.why.heldNote : r.why.refusedNote}
              </DeleteNote>
            ),
          )}
          {error === null ? <WaitNote {...props} /> : null}
          <KeptLine>{r.keptShort}</KeptLine>
        </>
      }
      footer={
        <DialogFooter key="stuck" className="justify-end">
          <Button variant="ghost" className="mr-auto" onClick={() => reveal(game)}>
            <FolderOpen />
            {r.showInExplorer}
          </Button>
          <Button variant="ghost" onClick={() => void forgetGame(game, false)}>
            <ListX />
            {r.rest.leave}
          </Button>
          <Button variant="primary" disabled={!settled || plan?.waitsFor != null || saves.backingUp} onClick={() => onStart()}>
            <RotateCw />
            {r.rest.retry}
          </Button>
        </DialogFooter>
      }
    />
  );
}

/** The game's own uninstaller is through; what it left may be saves or mods, so it is asked about. */
function Leftovers(props: ViewProps) {
  const { game, plan, error, failure, settled, saves, step, onStep, onStart } = props;
  const r = useT().remove;
  const folder = plan?.folder ?? game.installDir;
  const size = settled && plan ? formatBytes(plan.bytes) : null;
  const sure = step === "sure";
  const ready = settled && plan?.waitsFor == null && !saves.backingUp;
  const row = (open: boolean) => (
    <DeleteRow
      icon={FolderOpen}
      title={r.after.row}
      path={folder}
      size={size ?? <span className="font-sans text-muted-foreground">{error === null ? r.measuring : null}</span>}
      {...(open ? { open: { label: r.openGameFolder, run: () => openFolder(game) } } : {})}
    />
  );
  return (
    <Frame
      {...props}
      title={sure ? r.sure.title : r.after.title}
      text={sure ? r.after.sureText : r.after.text}
      body={
        <>
          <DeleteList label={r.whatLabel}>{row(true)}</DeleteList>
          <Refused error={error} failure={failure} />
          <Failure failure={failure} title={r.nothingNow} />
          <DeleteNote tone="warning" mark={WARNS} title={r.after.warn}>
            {r.after.warnNote}
          </DeleteNote>
          {error === null ? <WaitNote {...props} /> : null}
          <div className="pt-1">
            <KeptLine>{r.keptShort}</KeptLine>
          </div>
        </>
      }
      over={sure ? <DeleteList label={r.whatLabel}>{row(false)}</DeleteList> : null}
      footer={
        sure ? (
          <SureFooter label={r.sure.yes(size ?? "")} disabled={!ready} onYes={() => onStart()} onNo={() => onStep("ask")} />
        ) : (
          <DialogFooter key="ask" className="justify-end">
            <Button variant="ghost" onClick={() => void forgetGame(game, false)}>
              <ListX />
              {r.rest.leave}
            </Button>
            <Button variant="danger" disabled={!ready} onClick={() => onStep("sure")}>
              <DeleteLabel icon={settled || error !== null ? <Trash2 /> : <VantaLoader size={16} tone="mono" />} text={size === null ? r.del : r.delAsk(size)} widest={[r.delAsk("888,8 GB")]} />
            </Button>
          </DialogFooter>
        )
      }
    />
  );
}

/** Every file went; links stay on purpose, and the folder with them. */
function OnlyLinks(props: ViewProps & { links: number }) {
  const { game, links } = props;
  const r = useT().remove;
  return (
    <Frame
      {...props}
      title={r.onlyLinks.title(game.title)}
      text={r.onlyLinks.text}
      body={
        <>
          <DeleteNote mark={<Link2 className="text-muted-foreground" />} title={r.links(links)}>
            {r.linksNote}
          </DeleteNote>
          <KeptLine>{r.keptShort}</KeptLine>
        </>
      }
      footer={
        <DialogFooter key="links" className="justify-end">
          <Button variant="ghost" className="mr-auto" onClick={() => reveal(game)}>
            <FolderOpen />
            {r.showInExplorer}
          </Button>
          <Button onClick={() => void forgetGame(game, false)}>
            <ListX />
            {r.list.yes}
          </Button>
        </DialogFooter>
      }
    />
  );
}

/** A press this soon after the button came up was meant for the one that stood there. */
const TOO_SOON_MS = 500;

/**
 * The folder is not there any more (perhaps deleted by hand just now): all
 * that is left is the entry, and the setup files a try before this one was to
 * take along (`agreed`).
 */
function Missing(props: ViewProps & { agreed: readonly CompletedDownload[] }) {
  const { game, plan, failure, settled, onStart, agreed } = props;
  const t = useT();
  const r = t.remove;
  const [ticked, setTicked] = useState(true);
  // By id: with its game's folder gone, the list does not call the download installed any more.
  const completed = useTorrents((s) => s.completed);
  const there = agreed.filter((one) => completed?.some((item) => item.id === one.id && item.present && !item.setupWiped) ?? true);
  const goes = ticked ? there : [];
  const both = r.missing.yesWith(formatBytes(sizeOf(there)));
  const shownAt = useRef(0);
  useEffect(() => {
    shownAt.current = performance.now();
  }, []);
  return (
    <Frame
      {...props}
      title={r.missing.title(game.title)}
      text={r.missing.text}
      body={
        <>
          <DeleteList label={r.missing.row}>
            <DeleteRow icon={FolderX} title={r.missing.row} path={plan?.folder ?? game.installDir} />
          </DeleteList>
          {there.length > 0 ? (
            <DeleteList ticks label={r.whatLabel}>
              <DeleteRow
                icon={HardDriveDownload}
                title={r.setupsToo}
                note={r.setupsNote}
                size={formatBytes(sizeOf(there))}
                checked={ticked}
                onChange={setTicked}
                open={{ label: r.openSetupFolder, run: () => openSetups(there) }}
              />
            </DeleteList>
          ) : null}
          {failure ? <DeleteNote mark={FAILED} title={failure.message} /> : null}
          <DeleteNote mark={TELLS} title={r.missing.hint} />
          <KeptLine>{r.keptShort}</KeptLine>
        </>
      }
      footer={
        <DialogFooter key="missing" className="justify-end">
          <Button variant="ghost" onClick={closeUninstall}>
            {t.common.cancel}
          </Button>
          <Button variant={goes.length > 0 ? "danger" : "secondary"} disabled={!settled} onClick={() => (performance.now() - shownAt.current >= TOO_SOON_MS ? onStart(goes) : undefined)}>
            <DeleteLabel icon={goes.length > 0 ? <Trash2 /> : <ListX />} text={goes.length > 0 ? both : r.list.yes} widest={there.length > 0 ? [both] : []} />
          </Button>
        </DialogFooter>
      }
    />
  );
}
