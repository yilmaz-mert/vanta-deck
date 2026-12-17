import { AppWindow, CircleAlert, CloudUpload, ExternalLink, FolderOpen, Info, Trash2, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { backupGame, loadCloudGames, useCloud } from "@/app/cloud";
import { attemptDone, formatBytes } from "@/app/library";
import { closeUninstall, forgetGame, startUninstall, type UninstallTarget, useUninstall } from "@/app/uninstall";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Fact } from "@/components/game/MoveProgress";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { formatCount, getT, useT } from "@/i18n";
import { isActivePhase } from "@/lib/cloud-sync";
import { errorMessage, ipc, type UninstallPlan } from "@/lib/tauri";
import { saveAdvice, type UninstallEnd } from "@/lib/uninstall-rules";
import { cn } from "@/lib/utils";

/**
 * Removes a game from the disk: how it goes is read first (`library::uninstall`
 * in Rust), then Steam, its own uninstaller or Windows does it; only a folder
 * nobody else is responsible for is deleted here, after a second question.
 * Closing the dialog does not stop the work (`app/uninstall` follows it).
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

  if (plan === null) {
    return (
      <DialogContent title={leftover ? u.leftoverTitle(game.title) : u.title(game.title)}>
        <DialogBody>
          {error === null ? (
            <p className="flex items-center gap-3 text-[13px] text-muted-foreground">
              <VantaLoader size={16} className="shrink-0" />
              {u.reading}
            </p>
          ) : (
            <Line tone="error">{error}</Line>
          )}
        </DialogBody>
        <DialogFooter className="justify-end">
          <Button onClick={closeUninstall}>{t.common.close}</Button>
        </DialogFooter>
      </DialogContent>
    );
  }

  const start = () => {
    setConfirming(false);
    void startUninstall(game, plan, keepRecord);
  };

  const openFolder = () => void attemptDone(getT().library.notices.folderOpenFailed, () => ipc.library.openFolder(game.id));

  return (
    <DialogContent
      title={confirming ? u.confirmTitle : leftover ? u.leftoverTitle(game.title) : u.title(game.title)}
      description={leftover ? undefined : u.how[plan.method]}
    >
      {/* The second question lies over the first and keeps its height, so the footer stays where it was. */}
      <DialogBody className="grid">
        <div className={cn("col-start-1 row-start-1 min-w-0 space-y-4", confirming && "invisible")}>
          {ended ? <Line tone={ended.end === "kept" ? "info" : "warning"}>{endText(u, ended.end, ended.report.left)}</Line> : null}
          <PlanFacts plan={plan} />
          {plan.links > 0 && plan.method === "folder" ? <Line tone="info">{u.links(plan.links)}</Line> : null}
          <SavesNote game={game} plan={plan} />
          {failure ? <Line tone={failure.declined ? "info" : "error"}>{failure.message}</Line> : null}
          {(plan.method === "own" || plan.method === "folder") && !leftover ? (
            <label className="flex cursor-pointer items-start gap-3 text-[13px] leading-relaxed text-foreground">
              <input
                type="checkbox"
                checked={keepRecord}
                onChange={(e) => setKeepRecord(e.target.checked)}
                className="mt-0.5 size-4 shrink-0 accent-brand-control"
              />
              <span>
                {u.keepRecord}
                <span className="block text-[12px] text-muted-foreground">{u.keepRecordHint}</span>
              </span>
            </label>
          ) : null}
        </div>
        {confirming ? (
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
          {plan.method !== "record" ? (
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
          <Action plan={plan} leftover={leftover} onStart={start} onAsk={() => setConfirming(true)} />
        </DialogFooter>
      )}
    </DialogContent>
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

/** The one step that fits the way this game goes. Only deleting asks again. */
function Action({ plan, leftover, onStart, onAsk }: { plan: UninstallPlan; leftover: boolean; onStart: () => void; onAsk: () => void }) {
  const t = useT().library;
  const u = t.uninstall;
  switch (plan.method) {
    case "steam":
      return (
        <Button variant="primary" onClick={onStart}>
          <ExternalLink />
          {u.openSteam}
        </Button>
      );
    case "own":
      return (
        <Button variant="primary" onClick={onStart}>
          <AppWindow />
          {u.openOwn}
        </Button>
      );
    case "windows":
      return (
        <Button variant="primary" onClick={onStart}>
          <ExternalLink />
          {u.openWindows}
        </Button>
      );
    case "folder":
      return (
        <Button variant="danger" onClick={onAsk}>
          <Trash2 />
          {leftover ? u.deleteRest : u.deleteFolder}
        </Button>
      );
    case "record":
      return (
        <Button variant="danger" onClick={onStart}>
          <Trash2 />
          {t.detail.remove}
        </Button>
      );
  }
}

/** The folder as it is now: where, how much and what is in it. */
function PlanFacts({ plan }: { plan: UninstallPlan }) {
  const u = useT().library.uninstall;
  // Steam and a missing folder are not measured.
  const measured = plan.method !== "steam" && plan.method !== "record";
  return (
    <dl className={cn("grid gap-x-6 gap-y-3 rounded-xl border border-card-border px-4 py-3.5", measured && "grid-cols-[minmax(0,1fr)_auto]")}>
      <Fact term={u.folder}>
        <span className="block break-all select-text">{plan.folder}</span>
      </Fact>
      {measured ? (
        <Fact term={u.size} className="text-right">
          {formatBytes(plan.bytes)}
        </Fact>
      ) : null}
      {plan.uninstaller ? <Fact term={u.uninstaller}>{plan.uninstaller}</Fact> : null}
      {plan.contents.length > 0 ? (
        <Fact term={u.contents(formatCount(plan.files))} className="col-span-full">
          <span className="text-[12px] break-words text-muted-foreground">
            {plan.contents.join(" · ")}
            {plan.moreContents > 0 ? <span className="font-sans"> {u.more(plan.moreContents)}</span> : null}
          </span>
        </Fact>
      ) : null}
    </dl>
  );
}

/** Whether the saves go with the folder, and the backup to take first. */
function SavesNote({ game, plan }: { game: UninstallTarget; plan: UninstallPlan }) {
  const u = useT().library.uninstall;
  const known = useCloud((s) => s.games !== null);
  const saves = useCloud((s) => s.games?.find((g) => g.gameId === game.id) ?? null);
  const connected = useCloud((s) => s.status?.connected === true);
  const job = useCloud((s) => s.jobs[game.id]);
  useEffect(() => {
    if (useCloud.getState().games === null) loadCloudGames();
  }, []);

  const advice = known ? saveAdvice(saves, plan.folder, plan.method) : null;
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
