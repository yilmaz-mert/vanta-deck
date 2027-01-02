import { CloudAlert, CloudCheck, CloudOff, EyeOff, Gamepad2 } from "lucide-react";
import { useCloud, useCloudGames } from "@/app/cloud";
import { formatBytes, formatPlaytime, useLibrary } from "@/app/library";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { Figure } from "@/components/ui/figure";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { MoveGameIconButton, UninstallIconButton } from "@/features/library";
import { formatCount, useT } from "@/i18n";
import { Dot, Dotted, Rich } from "@/i18n/rich";
import { playtimeOfPlayed } from "@/lib/copies";
import { assetUrl, type CloudGame, type GameStorage } from "@/lib/tauri";
import { freedBytes, freeSpaceSuggestion, IDLE_DAYS, type SpacePick, type SpaceSuggestion } from "./free-space";
import { useSystem } from "./system-store";

function useSuggestion(): SpaceSuggestion<GameStorage> | null {
  const games = useSystem((s) => s.games);
  const library = useLibrary((s) => s.games);
  const running = useLibrary((s) => s.running);
  const hidden = useUiStore((s) => s.prefs.freeSpaceHidden);
  if (!games) return null;
  const keep = new Set(Object.keys(running));
  // "Oynuyorum" (Step 16.19) says the user is still on it.
  for (const g of library) if (g.isFavorite || g.playState === "playing") keep.add(g.id);
  return freeSpaceSuggestion(games, {
    now: Date.now() / 1000,
    addedAt: new Map(library.map((g) => [g.id, g.addedAt])),
    keep,
    hidden: new Set(hidden),
  });
}

/**
 * "Yer açma önerisi" (Step 16.18): big games not opened for a long time,
 * under the drives. Only offers the library's own move and uninstall
 * buttons; nothing is removed from here on its own. Favourites, games marked
 * "Oynuyorum" and running games never show; "Bunu önerme" keeps a game out until brought back.
 */
export function FreeSpaceCard() {
  const fs = useT().maintenance.storage.freeSpace;
  const suggestion = useSuggestion();
  const showAgain = useUiStore((s) => s.showFreeSpaceAgain);
  if (!suggestion || (suggestion.picks.length === 0 && suggestion.hidden === 0)) return null;
  const { picks, hidden } = suggestion;

  return (
    <Panel>
      <PanelHeader
        title={fs.title}
        aside={
          picks.length > 0 ? (
            <span className="tabular-nums text-[12px] text-muted-foreground">
              {fs.games(formatCount(picks.length), picks.length)}
              <Dot />
              <span className="numeric text-foreground"><Figure>{formatBytes(freedBytes(picks))}</Figure></span>
            </span>
          ) : undefined
        }
      />
      {picks.length > 0 ? (
        <>
          <p className="-mt-1 px-5 pb-2 text-[12px] leading-relaxed text-faint">{fs.intro(formatCount(IDLE_DAYS))}</p>
          <Rows picks={picks} />
        </>
      ) : null}
      {hidden > 0 ? (
        <p className="flex items-center gap-3 border-t border-hairline px-5 py-2 text-[12px] text-faint">
          <span className="min-w-0 flex-1">{fs.hiddenLine(formatCount(hidden), hidden)}</span>
          <Button size="sm" variant="ghost" onClick={showAgain}>
            {fs.showAgain}
          </Button>
        </p>
      ) : null}
    </Panel>
  );
}

function Rows({ picks }: { picks: SpacePick<GameStorage>[] }) {
  const cloud = useCloud((s) => s.games);
  useCloudGames();
  const byId = cloud ? new Map(cloud.map((c) => [c.gameId, c])) : null;
  return (
    <ul>
      {picks.map((p) => (
        <Row key={p.game.gameId} pick={p} cloud={byId ? (byId.get(p.game.gameId) ?? "none") : null} />
      ))}
    </ul>
  );
}

function Row({ pick, cloud }: { pick: SpacePick<GameStorage>; cloud: CloudGame | "none" | null }) {
  const fs = useT().maintenance.storage.freeSpace;
  const hide = useUiStore((s) => s.hideFreeSpace);
  const g = pick.game;
  const days = formatCount(pick.idleDays);
  const playtime = formatPlaytime(useLibrary((s) => playtimeOfPlayed(s.games.find((l) => l.id === g.gameId))));
  return (
    <li className="flex items-center gap-3 border-t border-hairline px-5 py-2.5 first:border-t-0">
      <Cover path={g.coverPath} />
      <div className="min-w-0 flex-1">
        <p className="truncate text-[13px] text-foreground">{g.title}</p>
        <p className="mt-0.5 flex min-w-0 flex-wrap items-center gap-x-3 gap-y-0.5 text-[12px] text-muted-foreground">
          <span className="tabular-nums"><Dotted text={pick.never ? fs.never(days) : fs.idle(days)} /></span>
          {playtime ? <span className="tabular-nums text-faint"><Rich text={fs.played("{time}")} values={{ time: <span className="numeric"><Figure>{playtime}</Figure></span> }} /></span> : null}
          <SaveLine cloud={cloud} />
        </p>
      </div>
      <span className="numeric w-[72px] shrink-0 text-right text-[13px] text-foreground"><Figure>{formatBytes(g.sizeBytes ?? 0)}</Figure></span>
      <span className="flex shrink-0 items-center">
        <MoveGameIconButton gameId={g.gameId} folderMissing={false} />
        <UninstallIconButton gameId={g.gameId} />
        <Button size="icon" variant="ghost" aria-label={fs.hide(g.title)} title={fs.hideShort} onClick={() => hide(g.gameId)}>
          <EyeOff aria-hidden />
        </Button>
      </span>
    </li>
  );
}

/** Whether the saves are safe before an uninstall; nothing until the cloud list is read. */
function SaveLine({ cloud }: { cloud: CloudGame | "none" | null }) {
  const fs = useT().maintenance.storage.freeSpace;
  if (cloud === null) return null;
  if (cloud === "none" || cloud.ignored || cloud.paths.length === 0 || cloud.state === "noPaths" || cloud.state === "noFiles")
    return (
      <span className="inline-flex items-center gap-1 text-faint">
        <CloudOff className="size-3.5" aria-hidden />
        {fs.saveUnknown}
      </span>
    );
  if (cloud.state === "upToDate")
    return (
      <span className="inline-flex items-center gap-1">
        <CloudCheck className="size-3.5 text-brand" aria-hidden />
        {fs.saveBacked}
      </span>
    );
  return (
    <span className="inline-flex items-center gap-1 text-warning">
      <CloudAlert className="size-3.5" aria-hidden />
      {cloud.state === "changed" ? fs.saveChanged : fs.saveNever}
    </span>
  );
}

function Cover({ path }: { path: string | null }) {
  const src = assetUrl(path);
  return (
    <span className="grid h-[42px] w-7 shrink-0 place-items-center overflow-hidden rounded-sm border border-hairline bg-elevated">
      {src ? (
        <img src={src} alt="" width={28} height={42} loading="lazy" className="size-full object-cover" />
      ) : (
        <Gamepad2 className="size-3.5 text-faint" aria-hidden />
      )}
    </span>
  );
}
