import { FolderOpen, Play } from "lucide-react";
import { revealFile, watchTitle } from "@/app/media";
import { usePlayer, useWatching } from "@/app/player";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { GameCover } from "@/components/game/GameCover";
import { Button } from "@/components/ui/button";
import { Panel } from "@/components/ui/panel";
import { ProgressBar } from "@/components/ui/progress-bar";
import { useT } from "@/i18n";
import { Dotted } from "@/i18n/rich";
import { formatEta } from "@/lib/format";
import type { TitleCard } from "@/lib/tauri";
import { useSteady } from "@/lib/use-steady";
import { cn } from "@/lib/utils";
import { endsAt, goingOn, markOf, shareOf } from "./media-view";

/** What was begun, and the next episode of a series, side by side on one strip of paper: as many as fit, never a second line. */
export function GoOnRow({ titles, now }: { titles: readonly TitleCard[]; now: number }) {
  const t = useT().media.goOn;
  const begun = goingOn(titles);
  if (begun.length === 0) return null;
  return (
    <Panel aria-label={t.title} className="mt-6 pt-4 pb-5">
      <h2 className="px-5 text-[15px] font-semibold tracking-[-0.01em] text-foreground">{t.title}</h2>
      <ul className="mt-3 flex">
        {begun.map((title, i) => (
          <Begun key={title.id} title={title} now={now} className={i === 2 ? "hidden @4xl:flex" : undefined} />
        ))}
      </ul>
    </Panel>
  );
}

function Begun({ title, now, className }: { title: TitleCard; now: number; className?: string | undefined }) {
  const m = useT();
  const openTitle = useUiStore((s) => s.openTitle);
  const canWatch = useWatching();
  const fileId = title.upNext?.fileId ?? null;
  const busy = useSteady(usePlayer((s) => fileId !== null && (s.opening?.id === fileId || s.state?.preparing === fileId)));
  const mark = markOf(title.upNext, m);
  const left = title.left === null ? null : title.goesOn ? m.media.left(formatEta(title.left)) : formatEta(title.left);
  const words = title.goesOn ? m.media.page.goOn : m.media.page.watch;
  return (
    <li className={cn("flex min-w-0 flex-1 items-center gap-4 border-hairline px-5 not-first:border-l", className)}>
      <button type="button" aria-label={m.media.card.open(title.name)} onClick={() => openTitle(title.id)} className="w-12 shrink-0 overflow-hidden rounded-lg border border-hairline outline-none hover:border-hairline-strong focus-visible:ring-2 focus-visible:ring-ring">
        <GameCover game={{ id: title.id, title: title.name, coverPath: title.coverPath }} eager />
      </button>
      <div className="min-w-0 flex-1">
        <p className="truncate text-[13px] font-medium text-foreground" title={title.name}>
          {title.name}
        </p>
        <p className="mt-0.5 truncate text-[12px] tabular-nums text-muted-foreground">
          <Dotted text={[mark === null || title.goesOn ? mark : m.media.card.next(mark), left].filter((x) => x !== null).join(" · ")} />
        </p>
        <ProgressBar value={shareOf(title)} label={m.media.goOn.label(title.name)} state="neutral" size="sm" className="mt-2" />
        <p className="mt-1.5 truncate text-[12px] tabular-nums text-faint">{title.left === null ? "\u00a0" : m.media.ends(endsAt(now, title.left))}</p>
      </div>
      {canWatch !== false ? (
        <Button size="icon" className="size-9" disabled={canWatch === null} aria-label={title.goesOn ? m.media.card.goOn(title.name) : m.media.card.watch(title.name)} title={words} onClick={() => watchTitle(title)}>
          {busy ? <VantaLoader size={16} tone="mono" /> : <Play />}
        </Button>
      ) : (
        <Button size="icon" className="size-9" aria-label={m.media.page.reveal} title={m.media.page.reveal} onClick={() => fileId !== null && void revealFile(fileId)}>
          <FolderOpen />
        </Button>
      )}
    </li>
  );
}
