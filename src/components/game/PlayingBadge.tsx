import type { ReactNode } from "react";
import { useLibrary } from "@/app/library";
import { useT } from "@/i18n";
import { awaitedFrom } from "@/lib/stores";
import type { Game } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/**
 * Live "Oynanıyor" marker: pulsing accent dot + label (+ optional live clock).
 * `onImage`: it sits on a cover, whose colours no theme knows: dark glass and
 * white text in every theme (like the screenshot counters). Elsewhere it takes
 * the theme's text on a light accent tint, as the large one does.
 *
 * Until a game that Steam (another store, Windows) was asked for is seen, it
 * says "Steam bekleniyor" and leaves `children` out. The large one keeps the
 * room of both texts, so the buttons beside it stay when the game appears; on
 * a cover the waiting text goes without the dot, it is wider.
 */
export function PlayingBadge({
  game,
  size = "sm",
  onImage = false,
  className,
  children,
}: {
  game: Game;
  size?: "sm" | "lg";
  onImage?: boolean;
  className?: string;
  /** Extra content after the label, e.g. a `SessionClock`. */
  children?: ReactNode;
}) {
  const t = useT().library;
  const awaited = useLibrary((s) => game.id in s.awaiting);
  const waiting = t.awaiting(awaitedFrom(game));
  return (
    <span
      className={cn(
        "inline-flex items-center rounded-md border font-medium whitespace-nowrap",
        onImage ? "border-white/20 bg-black/60 text-white backdrop-blur-sm" : "border-brand/35 bg-brand/[0.08] text-foreground",
        size === "sm" ? "h-6 gap-1.5 px-2 text-[11px]" : "h-10 gap-2.5 rounded-lg px-4 text-[13px]",
        className,
      )}
    >
      {onImage && awaited ? null : (
        <span aria-hidden className={cn("live-dot shrink-0 rounded-full bg-brand", size === "sm" ? "size-1.5" : "size-2")} />
      )}
      {size === "lg" ? (
        <span className="grid items-center *:col-start-1 *:row-start-1">
          <span className={cn("flex items-center gap-2.5", awaited && "invisible")}>
            {t.playingLong}
            {children}
          </span>
          <span className={awaited ? undefined : "invisible"}>{waiting}</span>
        </span>
      ) : awaited ? (
        <span className="min-w-0 truncate" title={waiting}>
          {waiting}
        </span>
      ) : (
        <>
          {t.playing}
          {children}
        </>
      )}
    </span>
  );
}
