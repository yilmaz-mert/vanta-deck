import { motion } from "framer-motion";
import { Check, CircleAlert, Clock3, ExternalLink, ImageOff, ImagePlus, LockKeyhole, RotateCw, WifiOff } from "lucide-react";
import { type KeyboardEvent, lazy, type ReactNode, Suspense, useEffect, useLayoutEffect, useRef, useState } from "react";
import { closeCoverKey, fillCovers, stillOpen, useCoverKey } from "@/app/cover-key";
import { hasMissingArtwork, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { CoverPlate, GameCover } from "@/components/game/GameCover";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { KeyCombo } from "@/components/ui/kbd";
import { getT, useT } from "@/i18n";
import { inPlaces, KEY_LENGTH, notLookedFor, type NotTaken, notTaken, type Paste, readPaste } from "@/lib/cover-key";
import { DUR, EASE_OUT } from "@/lib/motion";
import { errorMessage, type Game, IpcCallError, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { SitePictures } from "./SitePictures";

const ArtworkPicker = lazy(() => import("./ArtworkPicker").then((m) => ({ default: m.ArtworkPicker })));

/** Where the key in the field stands. */
type Asked = { at: "idle" | "checking" | "accepted" | NotTaken } | { at: "wrong"; paste: Exclude<Paste, { is: "key" }> };

/** The loader's tick is seen before the window goes on. */
const TICK_MS = 650;
/** Up to four stand large, up to nine small; more are counted in the last place. */
const LARGE = 4;
const SMALL = 9;

export function CoverKeyDialog() {
  const open = useCoverKey((s) => s.reason !== null);
  const visit = useCoverKey((s) => s.visit);
  return open ? <Open key={visit} visit={visit} /> : null;
}

/**
 * The games without a cover stand on the left from the first moment, the way to the key beside
 * them; the covers land in their own places. Both sides keep their size in every state.
 */
function Open({ visit }: { visit: number }) {
  const t = useT().library.coverKey;
  const reason = useCoverKey((s) => s.reason) ?? "covers";
  // The games it opened with: a cover that lands stays in its place.
  const [asked] = useState(() => (reason === "pick" || reason === "change" ? [] : useLibrary.getState().games.filter((g) => g.coverPath === null).map((g) => g.id)));
  const [run, setRun] = useState<"no" | "on" | "over">("no");
  const [failed, setFailed] = useState(0);
  const [tries, setTries] = useState(0);
  const [refused, setRefused] = useState(false);
  const [picking, setPicking] = useState<string | null>(null);
  const covers = useLibrary((s) => s.games).filter((g) => asked.includes(g.id));
  const pageOpened = useCoverKey((s) => s.pageOpened);
  const picked = covers.find((g) => g.id === picking);

  const fill = async () => {
    setRun("on");
    const report = await fillCovers(visit);
    // Taken a moment ago, not known any more: back to the field.
    setRefused(report?.keyRefused === true);
    setFailed(notLookedFor(report, useLibrary.getState().games.filter((g) => asked.includes(g.id) && g.coverPath === null).length));
    setTries((n) => n + 1);
    setRun(report?.keyRefused ? "no" : "over");
  };

  // The answer may come after the window was closed: the covers are looked for all the same.
  const accepted = async () => {
    await useLibrary.getState().refreshKeyStatus();
    const { then } = useCoverKey.getState();
    const here = stillOpen(visit);
    if (here && covers.length > 0) return void fill();
    if (here) closeCoverKey();
    notify({ tone: "success", title: getT().settings.library.sgdbSaved });
    if (reason !== "change" && useLibrary.getState().games.some(hasMissingArtwork)) void fillCovers(visit);
    if (here) then?.();
  };

  if (picked) {
    return (
      <Dialog open onOpenChange={(open) => !open && setPicking(null)}>
        <DialogContent size="lg" title={t.pickFor(picked.title)} description={t.pickHint}>
          <Suspense fallback={null}>
            <ArtworkPicker game={picked} kind="cover" onDone={() => setPicking(null)} />
          </Suspense>
        </DialogContent>
      </Dialog>
    );
  }

  // Trying again comes first; where that did not help either, a cover can be picked all the same.
  const stuck = failed > 0 && tries > 1;
  const width = covers.length === 0 ? "w-[min(520px,calc(100vw-48px))]" : covers.length === 2 ? "w-[min(610px,calc(100vw-48px))]" : "w-[min(720px,calc(100vw-48px))]";
  return (
    <Dialog open onOpenChange={(open) => !open && closeCoverKey()}>
      <DialogContent className={width} pinned={pageOpened && run === "no"} title={t.titles[reason]} description={run === "no" ? t.bodies[reason] : t.fromNowOn}>
        {run === "no" ? (
          <KeySteps visit={visit} covers={covers} refused={refused} onAccepted={() => void accepted()} />
        ) : (
          <Shell covers={covers} run={run} onPick={failed > 0 && !stuck ? undefined : setPicking} button={<ResultButton run={run} failed={failed} onRetry={() => void fill()} />}>
            <Outcome games={covers} run={run} failed={failed} stuck={stuck} />
          </Shell>
        )}
      </DialogContent>
    </Dialog>
  );
}

/** The frame both halves of the way share: covers, what goes on beside them, one note and one button. */
function Shell({ covers, run, onPick, note, button, children }: { covers: readonly Game[]; run: "no" | "on" | "over"; onPick?: ((id: string) => void) | undefined; note?: ReactNode; button: ReactNode; children: ReactNode }) {
  const t = useT().library.coverKey;
  return (
    <>
      <DialogBody className="pt-1">
        <div className="flex h-[312px] gap-8">
          {covers.length > 0 ? <Slots games={covers} run={run} onPick={onPick} /> : null}
          <div className="min-w-0 flex-1">{children}</div>
        </div>
      </DialogBody>
      <DialogFooter className="justify-between">
        {note ?? (
          <p className="flex min-w-0 items-start gap-1.5 text-[12px] leading-[18px] text-muted-foreground">
            <LockKeyhole className="mt-[2px] size-3.5 shrink-0" aria-hidden />
            <span className="text-pretty">{t.kept}</span>
          </p>
        )}
        {button}
      </DialogFooter>
    </>
  );
}

/** Focus a frame after mounting: over another window (a game's edit window) that one still holds it during the first. */
function useFirstFocus(target: () => HTMLElement | null) {
  const first = useRef(target);
  useEffect(() => {
    const frame = requestAnimationFrame(() => first.current()?.focus());
    return () => cancelAnimationFrame(frame);
  }, []);
}

function ResultButton({ run, failed, onRetry }: { run: "on" | "over"; failed: number; onRetry: () => void }) {
  const t = useT().library.coverKey;
  const { close } = useT().common;
  if (run === "on") return <Button onClick={closeCoverKey}>{close}</Button>;
  return <NextButton key={failed > 0 ? "retry" : "ok"} icon={failed > 0 ? <RotateCw /> : <Check />} text={failed > 0 ? t.retry : t.ok} onClick={failed > 0 ? onRetry : closeCoverKey} />;
}

function NextButton({ icon, text, onClick }: { icon: ReactNode; text: string; onClick: () => void }) {
  const button = useRef<HTMLButtonElement>(null);
  useFirstFocus(() => button.current);
  return (
    <Button ref={button} variant="primary" onClick={onClick}>
      {icon}
      {text}
    </Button>
  );
}

// ── The user's own gaps, and the covers that land in them ─────────────────

function Slots({ games, run, onPick }: { games: readonly Game[]; run: "no" | "on" | "over"; onPick?: ((id: string) => void) | undefined }) {
  const t = useT().library.coverKey;
  const n = games.length;
  const small = n > LARGE;
  const shown = n > SMALL ? inPlaces(games, SMALL - 1, run === "over" && onPick !== undefined) : games;
  return (
    <ul aria-label={t.slots} className={cn("grid h-full shrink-0 content-start", n === 1 ? "w-[208px]" : n === 2 ? "w-[100px] gap-2.5" : small ? "w-[210px] grid-cols-3 gap-2" : "w-[210px] grid-cols-2 gap-2.5")}>
      {shown.map((game) => (
        <Slot key={game.id} game={game} small={small} run={run} onPick={onPick} />
      ))}
      {n > SMALL ? (
        <li aria-label={t.more(n - shown.length)} className="numeric grid aspect-[2/3] place-items-center rounded-[10px] border border-dashed border-hairline-strong text-[13px] text-muted-foreground">
          +{n - shown.length}
        </li>
      ) : null}
    </ul>
  );
}

function Slot({ game, small, run, onPick }: { game: Game; small: boolean; run: "no" | "on" | "over"; onPick?: ((id: string) => void) | undefined }) {
  const t = useT().library.coverKey;
  const looking = useLibrary((s) => s.artwork?.title === game.title);
  const missing = game.coverPath === null;
  if (missing && run === "over" && onPick) {
    return (
      <li>
        <button
          type="button"
          onClick={() => onPick(game.id)}
          aria-label={t.pickFor(game.title)}
          title={small ? t.pickFor(game.title) : undefined}
          className="flex aspect-[2/3] w-full flex-col items-center justify-center gap-1.5 rounded-[10px] border border-hairline-strong bg-elevated px-1.5 text-center text-[13px] font-medium text-foreground outline-none hover:bg-elevated-hover focus-visible:ring-2 focus-visible:ring-ring"
        >
          <ImagePlus className="size-4" aria-hidden />
          {small ? null : (
            <>
              {t.pick}
              <span className="line-clamp-2 text-[11px] leading-snug font-normal text-muted-foreground">{game.title}</span>
            </>
          )}
        </button>
      </li>
    );
  }
  return (
    <li title={small ? game.title : undefined} className={cn("@container relative aspect-[2/3] overflow-hidden rounded-[10px] border bg-elevated", missing ? "border-dashed border-hairline-strong" : "border-hairline-strong")}>
      <CoverPlate id={game.id} title={game.title} />
      {missing ? (
        run === "on" && looking ? <VantaLoader size={small ? 16 : 20} className="absolute top-2 right-2" /> : null
      ) : (
        // Over the plate it falls on: nothing blinks while the picture is decoded.
        <motion.div className="absolute inset-0" initial={{ opacity: 0, y: -14, scale: 1.05 }} animate={{ opacity: 1, y: 0, scale: 1 }} transition={{ duration: DUR.slow, ease: EASE_OUT }}>
          <GameCover game={game} eager className="size-full" />
        </motion.div>
      )}
    </li>
  );
}

/** Beside the covers, in the middle: what goes on, then what came of it. The mark keeps its place. */
function Outcome({ games, run, failed, stuck }: { games: readonly Game[]; run: "on" | "over"; failed: number; stuck: boolean }) {
  const t = useT().library.coverKey;
  const now = useLibrary((s) => s.artwork?.title);
  const left = games.filter((g) => g.coverPath === null);
  const [first] = left;
  const landed = games.length - left.length;
  const title = run === "on" ? t.looking : landed > 0 ? t.came(landed) : failed > 0 ? t.cutShort : t.noneCame;
  const text =
    run === "on"
      ? first && left.some((g) => g.title === now)
        ? t.lookingFor(now ?? "")
        : t.lookingAll
      : failed > 0
        ? (stuck ? t.stillFailed : t.someFailed)(failed)
        : first === undefined
          ? t.allDone
          : left.length === 1
            ? t.oneLeft(first.title)
            : t.someLeft(left.length);
  return (
    <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ duration: DUR.base }} role="status" className="flex h-full flex-col items-center justify-center pb-3 text-center">
      {run === "over" && failed > 0 ? (
        <CircleAlert className="size-9 text-warning" strokeWidth={1.5} aria-hidden />
      ) : run === "over" && landed === 0 ? (
        <ImageOff className="size-9 text-muted-foreground" strokeWidth={1.5} aria-hidden />
      ) : (
        <VantaLoader size={36} value={run === "on" ? landed / games.length : null} done={run === "over"} />
      )}
      <p className="mt-4 text-[15px] leading-6 font-semibold tracking-[-0.01em] text-foreground">{title}</p>
      {/* Two lines are kept for it, so the longer answers move nothing. */}
      <p className="mt-1 min-h-10 max-w-[38ch] text-[13px] leading-5 text-pretty text-muted-foreground">{text}</p>
      <p aria-hidden={run === "over"} className={cn("mt-3 text-[12px] leading-4 text-muted-foreground", run === "over" && "invisible")}>
        {t.goesOn}
      </p>
    </motion.div>
  );
}

// ── The way to the key ────────────────────────────────────────────────────

/** Nothing was said about the key: it stays in the field and is asked with again. */
const isKept = ({ at }: Asked) => at === "offline" || at === "busy" || at === "notStored";

/**
 * Two steps, both in place from the start: whoever has a key pastes it straight away.
 * Ctrl+V is caught anywhere in the window; the clipboard is never read by the app itself.
 */
function KeySteps({ visit, covers, refused, onAccepted }: { visit: number; covers: readonly Game[]; refused: boolean; onAccepted: () => void }) {
  const t = useT().library.coverKey;
  const opened = useCoverKey((s) => s.pageOpened);
  const [openFailed, setOpenFailed] = useState(false);
  const [value, setValue] = useState("");
  const [check, setCheck] = useState<Asked>({ at: refused ? "refused" : "idle" });
  const field = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLOListElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  useFirstFocus(() => (opened || refused ? field.current : opener.current));
  const settled = check.at === "checking" || check.at === "accepted";
  const kept = isKept(check);
  const hasKey = settled || kept;

  const ask = async (key: string) => {
    setValue(key);
    setCheck({ at: "checking" });
    try {
      await ipc.steamGridDb.setKey(key);
      setCheck({ at: "accepted" });
      window.setTimeout(onAccepted, TICK_MS);
    } catch (e) {
      if (!stillOpen(visit)) return notify({ tone: "error", title: getT().library.coverKey.notSaved, message: errorMessage(e) });
      setCheck({ at: notTaken(e instanceof IpcCallError ? (e.coded?.code ?? null) : null) });
    }
  };

  const take = (text: string) => {
    const paste = readPaste(text);
    if (paste.is === "key") return void ask(paste.key);
    // Only a link is shown again; what else is on the clipboard may be a secret, so the field masks it.
    setValue(text.trim());
    setCheck({ at: "wrong", paste });
    field.current?.focus();
  };

  // From its beginning, all of it selected: what is typed or pasted next takes its place.
  useLayoutEffect(() => {
    const input = field.current;
    if ((check.at !== "wrong" && check.at !== "refused") || !input) return;
    input.setSelectionRange(0, input.value.length, "backward");
    input.scrollLeft = 0;
  }, [check]);

  // The newest closures for the listeners below, which are set once.
  const live = useRef({ take, retry: () => {}, settled });
  useLayoutEffect(() => {
    live.current = { take, settled, retry: () => check.at === "offline" && void ask(value) };
  });
  useEffect(() => {
    const onPaste = (e: ClipboardEvent) => {
      // Another window may lie over this one (the palette, a question): what is pasted there is not for here.
      const into = e.target instanceof Element ? e.target.closest('[role="dialog"], [role="alertdialog"]') : null;
      if (live.current.settled || (into !== null && !into.contains(list.current))) return;
      e.preventDefault();
      live.current.take(e.clipboardData?.getData("text/plain") ?? "");
    };
    const onOnline = () => live.current.retry();
    // Back from the browser: the field is ready, no click needed.
    const onBack = () => useCoverKey.getState().pageOpened && field.current?.focus();
    document.addEventListener("paste", onPaste);
    window.addEventListener("online", onOnline);
    window.addEventListener("focus", onBack);
    return () => {
      document.removeEventListener("paste", onPaste);
      window.removeEventListener("online", onOnline);
      window.removeEventListener("focus", onBack);
    };
  }, []);

  const openPage = async () => {
    try {
      await ipc.steamGridDb.openKeyPage();
      setOpenFailed(false);
      useCoverKey.setState({ pageOpened: true });
      field.current?.focus();
    } catch {
      setOpenFailed(true);
    }
  };

  // The button is another one while the key is asked about: the field keeps the keyboard.
  const again = () => {
    field.current?.focus();
    void ask(value);
  };

  const type = (text: string) => {
    const paste = readPaste(text);
    if (paste.is === "key") return void ask(paste.key);
    setValue(text);
    setCheck({ at: "idle" });
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Enter" && !settled) {
      e.preventDefault();
      if (kept) void ask(value);
      else take(value);
    }
  };

  const wrong = check.at === "wrong" || check.at === "refused";
  const linkShown = check.at === "wrong" && check.paste.is === "link";
  const first = !opened && !hasKey && !wrong;
  return (
    <Shell
      covers={covers}
      run="no"
      note={
        openFailed ? (
          <p role="alert" className="flex min-w-0 items-start gap-1.5 text-[12px] leading-[18px] text-destructive">
            <CircleAlert className="mt-[2px] size-3.5 shrink-0" aria-hidden />
            {t.openFailed}
          </p>
        ) : undefined
      }
      button={
        kept ? (
          <Button variant="primary" onClick={again}>
            <RotateCw />
            {t.retry}
          </Button>
        ) : (
          <Button ref={opener} variant={opened || hasKey ? "secondary" : "primary"} disabled={settled} onClick={() => void openPage()}>
            <ExternalLink />
            {opened ? t.openAgain : t.open}
          </Button>
        )
      }
    >
      <ol ref={list} className="flex h-full flex-col justify-between">
        <Step n={1} state={first ? "now" : hasKey ? "done" : "later"} title={t.getTitle}>
          <SitePictures opened={opened} onOpen={() => !settled && void openPage()} />
        </Step>
        <Step n={2} state={check.at === "accepted" ? "done" : first ? "later" : "now"} title={<label htmlFor="cover-key">{t.pasteTitle}</label>} aside={<KeyCombo keys={["Ctrl", "V"]} />}>
          <div className="relative">
            <Input
              ref={field}
              id="cover-key"
              type={linkShown ? "text" : "password"}
              autoComplete="off"
              spellCheck={false}
              readOnly={settled}
              value={value}
              onChange={(e) => type(e.target.value)}
              onKeyDown={onKey}
              placeholder={t.placeholder}
              aria-invalid={wrong ? true : undefined}
              aria-describedby="cover-key-says"
              className={cn(
                "numeric placeholder:font-sans",
                settled && "pr-10",
                wrong ? "border-destructive/60 hover:border-destructive/60 focus-visible:border-destructive/60 focus-visible:ring-destructive/25" : opened && !hasKey && "border-brand hover:border-brand",
              )}
            />
            {settled ? <VantaLoader size={16} done={check.at === "accepted"} className="absolute top-2.5 right-3" /> : null}
          </div>
          <Says check={check} opened={opened} covers={covers.length > 0} />
        </Step>
      </ol>
    </Shell>
  );
}

function Step({ n, state, title, aside, children }: { n: number; state: "now" | "later" | "done"; title: ReactNode; aside?: ReactNode; children: ReactNode }) {
  return (
    <li aria-current={state === "now" ? "step" : undefined} className="flex gap-3">
      <span
        aria-hidden
        className={cn(
          "numeric grid size-6 shrink-0 place-items-center rounded-full border text-[12px] font-medium",
          state === "now" ? "border-foreground bg-foreground text-popover" : state === "done" ? "border-hairline bg-elevated text-foreground" : "border-hairline-strong text-muted-foreground",
        )}
      >
        {state === "done" ? <Check className="size-3.5" /> : n}
      </span>
      <div className="min-w-0 flex-1">
        <div className="mb-3 flex h-6 items-center justify-between gap-3">
          <h3 className="truncate text-[13px] font-medium text-foreground">{title}</h3>
          {aside}
        </div>
        {children}
      </div>
    </li>
  );
}

/** Under the field, always two lines high: what to do, what goes on or what was wrong. */
function Says({ check, opened, covers }: { check: Asked; opened: boolean; covers: boolean }) {
  const t = useT().library.coverKey;
  const error = check.at === "wrong" || check.at === "refused";
  const waits = isKept(check);
  const Icon = error || check.at === "notStored" ? CircleAlert : check.at === "offline" ? WifiOff : check.at === "busy" ? Clock3 : null;
  const text = (() => {
    switch (check.at) {
      case "wrong":
        return check.paste.is === "length" ? t.wrong.length(check.paste.length, KEY_LENGTH) : t.wrong[check.paste.is];
      case "idle":
        return !opened ? t.haveKey : covers ? t.waiting : t.waitingPlain;
      default:
        return t[check.at];
    }
  })();
  return (
    <p id="cover-key-says" role={error ? "alert" : "status"} className={cn("mt-2 flex h-9 items-start gap-1.5 text-[12px] leading-[18px]", error ? "text-destructive" : waits ? "text-foreground" : "text-muted-foreground")}>
      {Icon ? <Icon className={cn("mt-[2px] size-3.5 shrink-0", waits && "text-warning")} aria-hidden /> : null}
      <span className="text-pretty">{text}</span>
    </p>
  );
}
