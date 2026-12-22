import { AppWindow, CircleAlert, CloudUpload, ExternalLink, FolderOpen, Info, Trash2, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { backupGame, loadCloudGames, useCloud } from "@/app/cloud";
import { attemptDone, formatBytes } from "@/app/library";
import { closeUninstall, forgetGame, ignoreGame, startUninstall, type UninstallTarget, useUninstall } from "@/app/uninstall";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Fact } from "@/components/game/MoveProgress";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { formatCount, getT, useT } from "@/i18n";
import { isActivePhase } from "@/lib/cloud-sync";
import { STORE_NAME } from "@/lib/stores";
import { errorMessage, ipc, type Store, type UninstallMethod, type UninstallPlan } from "@/lib/tauri";
import { type RemovalChoice, removalChoice, saveAdvice, type UninstallEnd } from "@/lib/uninstall-rules";
import { cn } from "@/lib/utils";
import { innerFolder, storeStillLists } from "./move-rules";

/**
 * The one place a game is removed: from the disk, or only from the library.
 * How it leaves the disk is read first (`library::uninstall` in Rust), then
 * Steam, its own uninstaller or Windows does it; only a folder nobody else is
 * responsible for is deleted here, after a second question. Closing the dialog
 * does not stop the work (`app/uninstall` follows it).
 */
export function UninstallDialog() {
  const target = useUninstall((s) => s.target);
  return (
    <Dialog open={target !== null} onOpenChange={(open) => (open ? undefined : closeUninstall())}>
      {target ? <Removal key={target.id} game={target} /> : null}
    </Dialog>
  );
}

type PlanRead = { plan: UninstallPlan | null; error: string | null };
const UNREAD: PlanRead = { plan: null, error: null };

/** The plan of this game, read again after every try: what is on the disk may be new. */
function usePlan(gameId: string, working: boolean): PlanRead {
  const [read, setRead] = useState<PlanRead>(UNREAD);
  useEffect(() => {
    setRead(UNREAD);
    if (working) return;
    let gone = false;
    ipc.library
      .uninstallPlan(gameId)
      .then((plan) => !gone && setRead({ plan, error: null }))
      .catch((e: unknown) => !gone && setRead({ plan: null, error: errorMessage(e) }));
    return () => {
      gone = true;
    };
  }, [gameId, working]);
  return read;
}

function Removal({ game }: { game: UninstallTarget }) {
  const t = useT();
  const u = t.library.uninstall;
  const method = useUninstall((s) => (s.working?.gameId === game.id ? s.working.method : null));
  const ended = useUninstall((s) => (s.ended?.gameId === game.id ? s.ended : null));
  const failure = useUninstall((s) => (s.failure?.gameId === game.id ? s.failure : null));
  const { plan, error } = usePlan(game.id, method !== null);
  const [choice, setChoice] = useState<RemovalChoice | null>(null);
  const [notGame, setNotGame] = useState(false);
  const [keepRecord, setKeepRecord] = useState(false);
  const [confirming, setConfirming] = useState(false);
  // The game is not whole any more: what is left goes too, or stays without it.
  const leftover = ended?.end === "rest" || ended?.end === "stuck";

  if (method !== null) {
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
  const likely = plan?.method ?? (game.steamAppId === null ? "own" : "steam");
  const folder = plan?.folder ?? game.installDir;
  const inner = leftover ? null : innerFolder(folder);

  const start = () => {
    if (plan === null) return;
    setConfirming(false);
    void startUninstall(game, plan, keepRecord);
  };
  const openFolder = () => void attemptDone(getT().library.notices.folderOpenFailed, () => ipc.library.openFolder(game.id));

  return (
    <DialogContent title={confirming ? u.confirmTitle : leftover ? u.leftoverTitle(game.title) : u.title(game.title)}>
      {/* The second question lies over the first and keeps its height, so the footer stays where it was. */}
      <DialogBody className="grid">
        <div className={cn("col-start-1 row-start-1 min-w-0 space-y-4", confirming && "invisible")}>
          {ended ? <Line tone={ended.end === "kept" ? "info" : "warning"}>{endText(u, ended.end, ended.report.left)}</Line> : null}
          {leftover ? null : <Choices picked={picked} store={game.store} plan={plan} error={error} onPick={setChoice} />}
          {plan?.unsure ? <Line tone="warning">{u.unsure}</Line> : null}
          <PlanFacts folder={folder} plan={plan} measured={likely !== "steam" && likely !== "record" && error === null} />
          {/* Both answers' notes share one place: choosing moves nothing. */}
          <div className="grid">
            <div className={cn("col-start-1 row-start-1 min-w-0 space-y-4", picked !== "disk" && "invisible")}>
              {plan !== null && plan.links > 0 && plan.method === "folder" ? <Line tone="info">{u.links(plan.links)}</Line> : null}
              {inner !== null && plan?.method === "folder" ? <Line tone="warning">{t.library.innerFolder(inner)}</Line> : null}
              {error === null ? <SavesNote game={game} folder={folder} method={likely} /> : null}
              {failure ? <Line tone={failure.declined ? "info" : "error"}>{failure.message}</Line> : null}
              {leftover ? null : likely === "steam" || likely === "windows" ? (
                <Line tone="info">{u.leavesBySelf}</Line>
              ) : (
                <Check checked={keepRecord} onChange={setKeepRecord} label={u.keepRecord} hint={u.keepRecordHint} />
              )}
            </div>
            <div className={cn("col-start-1 row-start-1 min-w-0", picked !== "library" && "invisible")}>
              <Check checked={notGame} onChange={setNotGame} label={u.notGame} hint={u.notGameHint} />
            </div>
          </div>
        </div>
        {confirming && plan !== null ? (
          <div className="col-start-1 row-start-1 min-w-0">
            <p className="text-[13px] leading-relaxed text-foreground tabular-nums">{u.confirmBody(formatCount(plan.files), formatBytes(plan.bytes))}</p>
            <p className="numeric mt-3 rounded-lg border border-hairline bg-canvas px-3 py-2 text-[12px] break-all text-foreground select-text">{plan.folder}</p>
            {keepRecord ? null : <p className="mt-3 text-[12px] leading-relaxed text-muted-foreground">{u.recordToo}</p>}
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
      ) : (
        <DialogFooter key="ask" className="justify-end">
          {plan?.method !== "record" ? (
            <Button variant="ghost" className="mr-auto" onClick={openFolder}>
              <FolderOpen />
              {t.library.detail.openFolder}
            </Button>
          ) : null}
          {leftover ? (
            <Button onClick={() => (keepRecord ? closeUninstall() : void forgetGame(game))}>{keepRecord ? u.leave : u.leaveAndForget}</Button>
          ) : (
            <Button variant="ghost" onClick={closeUninstall}>
              {t.common.cancel}
            </Button>
          )}
          {picked === "library" ? (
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

/** One width for the last button, whatever it says. */
const ACTION = "min-w-48";

/** What "remove" means this time. Each answer says its consequence in one line. */
function Choices({ picked, store, plan, error, onPick }: { picked: RemovalChoice; store: Store | null; plan: UninstallPlan | null; error: string | null; onPick: (choice: RemovalChoice) => void }) {
  const u = useT().library.uninstall;
  const unavailable = error !== null || plan?.method === "record";
  const options: { id: RemovalChoice; label: string; text: string; disabled: boolean }[] = [
    { id: "disk", label: u.disk, text: error ?? (plan ? howText(u, plan, store) : u.diskReading), disabled: unavailable },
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
            <span className="mt-0.5 block text-[12px] leading-relaxed break-words text-muted-foreground">{text}</span>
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

function endText(u: Texts, end: UninstallEnd, left: number): string {
  switch (end) {
    case "kept":
      return u.kept;
    case "denied":
      return u.denied;
    case "stuck":
      return u.stuck(left);
    default:
      return u.rest;
  }
}

function howText(u: Texts, { method, uninstaller }: UninstallPlan, store: Store | null): string {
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

/** The folder as it is now: where, how much and what is in it. Keeps its size while that is read. */
function PlanFacts({ folder, plan, measured }: { folder: string; plan: UninstallPlan | null; measured: boolean }) {
  const u = useT().library.uninstall;
  return (
    <dl className={cn("grid gap-x-6 gap-y-3 rounded-xl border border-card-border px-4 py-3.5", measured && "grid-cols-[minmax(0,1fr)_auto]")}>
      <Fact term={u.folder}>
        <span className="block break-all select-text">{folder}</span>
      </Fact>
      {measured ? (
        <>
          <Fact term={u.size} className="text-right">
            {plan ? formatBytes(plan.bytes) : <span className="font-sans text-muted-foreground">{u.measuring}</span>}
          </Fact>
          <Fact term={plan ? u.contents(formatCount(plan.files)) : u.contentsTerm} className="col-span-full">
            <span className="block max-h-[8lh] min-h-[2lh] overflow-y-auto text-[12px] break-words text-muted-foreground">
              {plan?.contents.join(" · ")}
              {plan && plan.moreContents > 0 ? <span className="font-sans"> {u.more(plan.moreContents)}</span> : null}
            </span>
          </Fact>
        </>
      ) : null}
    </dl>
  );
}

/** Whether the saves go with the folder, and the backup to take first. */
function SavesNote({ game, folder, method }: { game: UninstallTarget; folder: string; method: UninstallMethod }) {
  const u = useT().library.uninstall;
  const known = useCloud((s) => s.games !== null);
  const saves = useCloud((s) => s.games?.find((g) => g.gameId === game.id) ?? null);
  const connected = useCloud((s) => s.status?.connected === true);
  const job = useCloud((s) => s.jobs[game.id]);
  useEffect(() => {
    if (useCloud.getState().games === null) loadCloudGames();
  }, []);

  const advice = known ? saveAdvice(saves, folder, method) : null;
  if (advice === null) return null;
  const backingUp = job !== undefined && isActivePhase(job.phase);
  const canBackUp = connected && saves !== null && !saves.ignored && (advice === "insideUnsaved" || advice === "unsaved");
  return (
    <div className={cn("flex items-center gap-4 rounded-xl border px-4 py-3", advice === "insideUnsaved" ? "border-warning/40 bg-warning/10" : "border-card-border")}>
      <p className={cn("min-w-0 flex-1 text-[12px] leading-relaxed", advice === "insideUnsaved" ? "text-foreground" : "text-muted-foreground")}>{u.saves[advice]}</p>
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
