import { ArrowLeft, FolderOpen, HardDrive, Pencil, Play, Star } from "lucide-react";
import { type ReactNode, Suspense, useEffect, useRef, useState } from "react";
import {
  attemptDone,
  formatDate,
  mutateGame,
  formatLastPlayed,
  formatPlaytime,
  launchGame,
  useLibrary,
} from "@/app/library";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { InkWash } from "@/components/brand/InkArt";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { GameCover } from "@/components/game/GameCover";
import { CoverStateBadge } from "@/components/game/PlayStateMark";
import { PlayStateButton } from "./PlayStateButton";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { SessionClock } from "@/components/game/SessionClock";
import { Button } from "@/components/ui/button";
import { ColophonGroup, ColophonLine } from "@/components/ui/colophon";
import { EmptyState } from "@/components/ui/empty-state";
import { Figure } from "@/components/ui/figure";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Switch } from "@/components/ui/switch";
import { GameCloudSection } from "@/features/cloud-save/GameCloudSection";
import { ReinstallRow } from "@/features/torrent";
import { getT, useT } from "@/i18n";
import { shownOrigin } from "@/lib/copies";
import { flyToGrid } from "@/lib/cover-flight";
import { hasStoreSwitch, isPackaged, ORIGIN_NAME, shownStoreId, startsThroughStore, STORE_NAME } from "@/lib/stores";
import { assetUrl, errorMessage, type Game, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

import { CopiesRow } from "./CopiesRow";
import { LaunchNotesPanel } from "./LaunchNotesPanel";
import { MoveGameRow } from "./MoveGameButton";
import { PatchNotesSection } from "./PatchNotesSection";
import { ScreenshotsSection } from "./ScreenshotsSection";
import { ReferenceLinks, TechLines, usePcgwInfo } from "./TechLines";
import { UninstallIconButton, UninstallRow } from "./UninstallButton";
import { useGameTone } from "./use-game-tone";
import { EditGameDialog } from "./views";

const HEX = /^#[0-9a-f]{6}$/i;

/** Buttons that shrink to their icon where the action row is short; the running badge takes more of it than Play. */
const LABELLED = {
  idle: { button: "@max-3xl:w-9 @max-3xl:px-0", text: "@max-3xl:hidden" },
  running: { button: "@max-4xl:w-9 @max-4xl:px-0", text: "@max-4xl:hidden" },
} as const;

export function GameDetailView({ id }: { id: string }) {
  const t = useT().library;
  const d = t.detail;
  const game = useLibrary((s) => s.games.find((g) => g.id === id));
  const load = useLibrary((s) => s.load);
  const startedAt = useLibrary((s) => s.running[id]);
  // Steam was asked for it, it is not there yet: nothing is played, no clock runs.
  const awaited = useLibrary((s) => id in s.awaiting);
  const closeGame = useUiStore((s) => s.closeGame);
  const [editing, setEditing] = useState(false);
  // The page takes the game's own tone as its accent while it is shown.
  const page = useRef<HTMLDivElement>(null);
  useGameTone(page, game?.accentColor && HEX.test(game.accentColor) ? game.accentColor : null);

  if (!game) {
    return load === "loading" ? null : (
      <EmptyState icon={HardDrive} art="errorBlot" title={d.notFound} description={d.notFoundBody}>
        <Button className="mt-5" onClick={closeGame}>
          <ArrowLeft />
          {d.backToLibrary}
        </Button>
      </EmptyState>
    );
  }

  const playingSince = awaited ? undefined : startedAt;
  const labelled = LABELLED[startedAt === undefined ? "idle" : "running"];

  return (
    <div ref={page} className="relative isolate">
      <div aria-hidden className="game-ambient pointer-events-none absolute -inset-x-8 -top-8 -z-10 h-[520px]" />
      <button
        type="button"
        data-part="back"
        onClick={() => {
          flyToGrid(game.id);
          closeGame();
        }}
        className="-ml-2 mb-4 inline-flex h-8 items-center gap-1.5 rounded-lg px-2 text-[13px] text-muted-foreground outline-none hover:bg-control-hover hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
      >
        <ArrowLeft className="size-4" aria-hidden />
        {d.library}
      </button>

      <Hero game={game} />

      {/* `data-cover-slot`: where a cover flight lands (`cover-flight.ts`); `data-part`: what opens after it. */}
      <div data-cover-slot={game.id} className="relative -mt-16 flex flex-wrap items-end gap-x-6 gap-y-4 px-6">
        <div className="relative w-[128px] shrink-0">
          <GameCover game={game} eager className="w-full rounded-lg border border-hairline-strong shadow-lift" />
          <CoverStateBadge state={game.playState} stamp />
        </div>
        {/* Opens once the cover has passed: a cover gliding over a visible logo looked like an edge cropping it. */}
        <div data-part="title" className="flex min-w-0 flex-1 flex-col gap-4 pb-1">
          <Title game={game} />
          <div className="flex flex-wrap items-center gap-2">
            <PlayControl game={game} startedAt={startedAt} />
            {/* One group: should it ever not fit beside Play, it moves as a whole. */}
            <div className="flex items-center gap-2">
              <Button
                className={labelled.button}
                aria-label={d.openFolder}
                title={d.openFolder}
                onClick={() => void attemptDone(t.notices.folderOpenFailed, () => ipc.library.openFolder(game.id))}
              >
                <FolderOpen />
                <span className={labelled.text}>{d.openFolder}</span>
              </Button>
              <Button className={labelled.button} aria-label={d.edit} title={d.edit} onClick={() => setEditing(true)}>
                <Pencil />
                <span className={labelled.text}>{d.edit}</span>
              </Button>
              <PlayStateButton game={game} labelled={labelled} />
              <FavoriteButton game={game} />
              <UninstallIconButton gameId={game.id} />
            </div>
          </div>
        </div>
      </div>

      <div data-part="body" className="mt-8 grid grid-cols-12 gap-3">
        {/* An excluded game has only a status strip for Cloud Save: playtime takes the row. */}
        <Panel className="col-span-12 @3xl:col-span-7 [:has(>[data-cloud-ignored])>&]:col-span-12">
          <PanelHeader title={d.playSection} />
          <dl className="grid grid-cols-2 gap-x-8 gap-y-5 px-5 pt-3 pb-5">
            <Stat term={d.totalTime} large>
              {formatPlaytime(game.totalPlaytimeSecs) ?? <span className="font-sans text-muted-foreground">{d.notYet}</span>}
            </Stat>
            <Stat term={d.lastPlayed} large words>
              {playingSince !== undefined ? (
                <span className="text-brand">{d.now}</span>
              ) : (
                <span className={game.lastPlayedAt === null ? "text-muted-foreground" : undefined}>
                  {formatLastPlayed(game.lastPlayedAt)}
                </span>
              )}
            </Stat>
            <Stat term={d.added} words>{formatDate(game.addedAt)}</Stat>
            <Stat term={d.thisSession}>
              {playingSince !== undefined ? <SessionClock startedAt={playingSince} /> : <span className="text-faint">—</span>}
            </Stat>
          </dl>
          <CopiesRow key={`copies-${game.id}`} game={game} />
        </Panel>

        <GameCloudSection gameId={game.id} running={startedAt !== undefined}>
          {(saves) => <Colophon key={`colophon-${game.id}`} game={game} saves={saves} />}
        </GameCloudSection>

        <Panel className="col-span-12">
          <PanelHeader title={d.install} className="pb-3" />
          <ViaStoreRow game={game} />
          {/* An Xbox game opens through Windows (`shell:AppsFolder`): no UAC prompt of ours to ask for. */}
          {isPackaged(game) ? null : <RunAsAdminRow game={game} />}
          <ShortcutRow key={`shortcut-${game.id}`} game={game} />
          <MoveGameRow key={`move-${game.id}`} game={game} />
          <ReinstallRow key={`reinstall-${game.id}`} game={game} />
          <UninstallRow game={game} />
        </Panel>

        <LaunchNotesPanel key={`launch-${game.id}`} game={game} />
        <ScreenshotsSection key={`shots-${game.id}`} game={game} running={startedAt !== undefined} />
        <PatchNotesSection key={game.id} gameId={game.id} title={game.title} />
      </div>

      <Suspense fallback={null}>{editing ? <EditGameDialog game={game} onClose={() => setEditing(false)} /> : null}</Suspense>
    </div>
  );
}

function Hero({ game }: { game: Game }) {
  const hero = assetUrl(game.heroPath);
  return (
    // The picture fades into the page itself (a mask, not a gradient to one colour): no box
    // bottom, no corners and no border line where the picture has already gone.
    // `data-part` (fades in on opening) wraps the masked frame instead of carrying the mask itself:
    // a mask on an element whose opacity or contents are animated can flicker on the GPU.
    <div data-part="hero">
      <div className="relative h-[260px] overflow-hidden rounded-xl border border-hairline bg-surface mask-b-from-60% @5xl:h-[320px] @7xl:h-[380px]">
        {hero ? (
          <img src={hero} alt="" width={1920} height={620} decoding="async" draggable={false} className="absolute inset-0 size-full object-cover" />
        ) : (
          // No picture of its own: a brush wash instead of a pattern.
          <InkWash className="absolute inset-x-[-8%] top-[4%] bottom-[-6%] text-faint ink-usu" />
        )}
      </div>
    </div>
  );
}

function Title({ game }: { game: Game }) {
  const logo = assetUrl(game.logoPath);
  return logo ? (
    <>
      <h1 className="sr-only">{game.title}</h1>
      {/* Its height is held before the file arrives: the buttons below do not move. */}
      <img
        src={logo}
        alt=""
        decoding="async"
        draggable={false}
        className="h-[84px] w-auto max-w-[min(420px,100%)] self-start object-contain object-left drop-shadow-[0_4px_24px_rgb(0_0_0/0.6)]"
      />
    </>
  ) : (
    <h1 className="text-[28px] leading-[1.05] font-semibold tracking-[-0.03em] text-balance text-foreground">{game.title}</h1>
  );
}

function PlayControl({ game, startedAt }: { game: Game; startedAt: number | undefined }) {
  const t = useT().library;
  const [starting, setStarting] = useState(false);
  if (startedAt !== undefined) {
    return (
      <PlayingBadge game={game} size="lg">
        <span className="numeric text-muted-foreground">
          <SessionClock startedAt={startedAt} />
        </span>
      </PlayingBadge>
    );
  }
  return (
    <Button
      variant="primary"
      className="h-10 px-5"
      disabled={starting}
      onClick={() => {
        setStarting(true);
        void launchGame(game).finally(() => setStarting(false));
      }}
    >
      {starting ? <VantaLoader tone="mono" /> : <Play className="fill-primary-foreground stroke-primary-foreground" aria-hidden />}
      {t.play}
    </Button>
  );
}

function FavoriteButton({ game }: { game: Game }) {
  const t = useT().library;
  return (
    <Button
      size="icon"
      aria-pressed={game.isFavorite}
      aria-label={game.isFavorite ? t.favoriteRemove : t.favoriteAdd}
      title={game.isFavorite ? t.favoriteRemove : t.favoriteAdd}
      className={cn("size-9", game.isFavorite && "text-brand")}
      onClick={() => void mutateGame(t.notices.favoriteFailed, () => ipc.library.setFavorite(game.id, !game.isFavorite))}
    >
      <Star fill={game.isFavorite ? "currentColor" : "none"} aria-hidden />
    </Button>
  );
}

/** "Masaüstünde kısayol": the file may have been deleted or renamed outside, so its state is asked, also on coming back and when the library changed (`game` is new then). */
function ShortcutRow({ game }: { game: Game }) {
  const d = useT().library.detail;
  const [on, setOn] = useState(false);
  const [saving, setSaving] = useState(false);
  // A question asked before the switch was turned, or while it is being done, knows nothing of it.
  const turns = useRef(0);
  useEffect(() => {
    let gone = false;
    const ask = () => {
      // Odd: it is being turned now, and its own answer comes.
      if (turns.current % 2 === 1) return;
      const asked = turns.current;
      void ipc.library
        .hasShortcut(game.id)
        .then((there) => !gone && asked === turns.current && setOn(there))
        .catch(() => {});
    };
    ask();
    window.addEventListener("focus", ask);
    return () => {
      gone = true;
      window.removeEventListener("focus", ask);
    };
  }, [game]);
  const toggle = async (wanted: boolean) => {
    turns.current += 1;
    setSaving(true);
    setOn(wanted);
    try {
      const there = await ipc.library.setShortcut(game.id, wanted);
      turns.current += 1;
      setOn(there);
    } catch (e) {
      turns.current += 1;
      setOn(!wanted);
      notify({ tone: "error", title: getT().library.detail.shortcutFailed, message: errorMessage(e) });
    }
    setSaving(false);
  };
  return (
    <div className="flex items-start gap-6 border-t border-hairline px-5 py-4">
      <div className="min-w-0 flex-1">
        <p id="shortcut-title" className="text-[13px] font-medium text-foreground">
          {d.shortcut}
        </p>
        <p id="shortcut-desc" className="mt-0.5 max-w-[72ch] text-[12px] leading-relaxed text-faint">
          {d.shortcutHint}
        </p>
      </div>
      <Switch checked={on} disabled={saving} onCheckedChange={(wanted) => void toggle(wanted)} aria-labelledby="shortcut-title" aria-describedby="shortcut-desc" />
    </div>
  );
}

/**
 * "Yönetici olarak başlat": the game starts through Windows' own UAC prompt.
 * Games whose exe demands it are elevated anyway; this skips the failed try.
 */
function RunAsAdminRow({ game }: { game: Game }) {
  const d = useT().library.detail;
  const [saving, setSaving] = useState(false);
  const toggle = async (enabled: boolean) => {
    setSaving(true);
    await mutateGame(getT().library.notices.settingFailed, () => ipc.library.setRunAsAdmin(game.id, enabled));
    setSaving(false);
  };
  return (
    <div className="flex items-start gap-6 border-t border-hairline px-5 py-4">
      <div className="min-w-0 flex-1">
        <p id="run-as-admin-title" className="text-[13px] font-medium text-foreground">
          {d.runAsAdmin}
        </p>
        <p id="run-as-admin-desc" className="mt-0.5 max-w-[72ch] text-[12px] leading-relaxed text-faint">
          {d.runAsAdminHint}
          {game.store && startsThroughStore(game) ? d.runAsAdminStore(STORE_NAME[game.store]) : null}
        </p>
      </div>
      <Switch
        checked={game.runAsAdmin}
        disabled={saving}
        onCheckedChange={(enabled) => void toggle(enabled)}
        aria-labelledby="run-as-admin-title"
        aria-describedby="run-as-admin-desc"
      />
    </div>
  );
}

/**
 * "<Mağaza> üzerinden başlat": the store's own launcher starts the game
 * instead of its `.exe`. Only stores that can do both have it; GOG games start
 * from the `.exe`, Xbox games only through Windows.
 */
function ViaStoreRow({ game }: { game: Game }) {
  const d = useT().library.detail;
  const [saving, setSaving] = useState(false);
  const store = game.store;
  // A Steam game whose app id is not known yet has nothing to start through.
  if (!hasStoreSwitch(store) || (store === "steam" && game.steamAppId === null)) return null;
  const name = STORE_NAME[store];
  const on = store === "steam" ? game.launchViaSteam : game.launchViaStore;
  const toggle = async (enabled: boolean) => {
    setSaving(true);
    await mutateGame(getT().library.notices.settingFailed, () => ipc.library.setLaunchViaStore(game.id, enabled));
    setSaving(false);
  };
  return (
    <div className="flex items-start gap-6 border-t border-hairline px-5 py-4">
      <div className="min-w-0 flex-1">
        <p id="via-store-title" className="text-[13px] font-medium text-foreground">
          {d.viaStore(name)}
        </p>
        <p id="via-store-desc" className="mt-0.5 max-w-[72ch] text-[12px] leading-relaxed text-faint">
          {d.viaStoreHint[store]}
        </p>
      </div>
      <Switch
        checked={on}
        disabled={saving}
        onCheckedChange={(enabled) => void toggle(enabled)}
        aria-labelledby="via-store-title"
        aria-describedby="via-store-desc"
      />
    </div>
  );
}

/** `words`: a date or a phrase, in the interface face; without it a measured value, in mono. */
function Stat({ term, large = false, words = false, children }: { term: string; large?: boolean; words?: boolean; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className={cn("mt-1 truncate text-foreground", words ? "tabular-nums" : "numeric", large ? "text-[20px] tracking-[-0.02em]" : "text-[13px]")}>
        {typeof children !== "string" || words ? children : large ? <Figure unit={12}>{children}</Figure> : <Figure>{children}</Figure>}
      </dd>
    </div>
  );
}

/**
 * What the game is, on one page like a book's colophon: where it stands on this
 * PC, what PCGamingWiki says about it, and (`saves`) where its saves are.
 */
function Colophon({ game, saves }: { game: Game; saves: ReactNode }) {
  const d = useT().library.detail;
  const tech = usePcgwInfo(game);
  const origin = shownOrigin(game);
  const id = shownStoreId(game);
  return (
    <Panel className="col-span-12 pb-2" aria-label={d.colophon}>
      <PanelHeader title={d.colophon} aside={<ReferenceLinks game={game} tech={tech} />} />
      <ColophonGroup>
        <PathLine term={d.exe} value={game.exePath} />
        <PathLine term={d.folder} value={game.installDir} />
        {game.store ? (
          <ColophonLine term={d.store}>
            {STORE_NAME[game.store]}
            {id ? <span className="numeric ml-3 text-[12px] text-muted-foreground select-text" title={d.storeId}><span className="sr-only">{d.storeId} </span>{id}</span> : null}
          </ColophonLine>
        ) : origin ? (
          <ColophonLine term={d.origin}>{ORIGIN_NAME[origin]}</ColophonLine>
        ) : null}
      </ColophonGroup>
      <TechLines tech={tech} />
      {saves}
    </Panel>
  );
}

function PathLine({ term, value }: { term: string; value: string }) {
  return (
    <ColophonLine term={term}>
      <span className="numeric block truncate text-[12px] select-text @max-3xl:wrap-anywhere @max-3xl:whitespace-normal" title={value}>
        {value}
      </span>
    </ColophonLine>
  );
}
