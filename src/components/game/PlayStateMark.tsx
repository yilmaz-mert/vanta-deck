import { AnimatePresence, motion } from "framer-motion";
import { InkArt, type InkName } from "@/components/brand/InkArt";
import { useT } from "@/i18n";
import type { PlayState } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { DUR, EASE_OUT } from "@/lib/motion";

const ART: Record<PlayState, InkName> = { playing: "statePlaying", finished: "stateFinished", dropped: "stateDropped" };

/** The brush mark of a game status, `size` px tall; the broken stroke is drawn wider. */
export function PlayStateIcon({ state, size = 18, className }: { state: PlayState; size?: number; className?: string | undefined }) {
  return <InkArt name={ART[state]} width={state === "dropped" ? Math.round(size * 1.5) : size} className={className} />;
}

/**
 * On a cover, bottom right: "Bitirdim" or "Bıraktım" in dark glass (white in
 * every theme, as `PlayingBadge onImage`). "Oynuyorum" is not shown here: it
 * sat too close to the running badge; the card's line says it instead.
 *
 * `stamp`: a state the user sets while this is on screen lands once (scale
 * and opacity only); one already there when the cover appears does not move.
 */
export function CoverStateBadge({ state, stamp = false, className }: { state: PlayState | null; stamp?: boolean; className?: string }) {
  const t = useT().library.playState;
  const shown = state === "finished" || state === "dropped" ? state : null;
  const badge = (s: PlayState) => (
    <span
      className={cn(
        "pointer-events-none inline-flex items-center gap-1.5 rounded-lg border border-white/20 bg-black/60 py-1 pr-2 pl-1.5 text-[11px] font-medium text-white backdrop-blur-sm",
        className,
      )}
    >
      <PlayStateIcon state={s} size={16} />
      {t[s]}
    </span>
  );
  if (!stamp) return shown ? badge(shown) : null;
  return (
    <AnimatePresence initial={false}>
      {shown ? (
        <motion.span
          key={shown}
          className="pointer-events-none absolute right-2 bottom-2"
          initial={{ opacity: 0, scale: 1.35 }}
          animate={{ opacity: 1, scale: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: DUR.base, ease: EASE_OUT }}
        >
          {badge(shown)}
        </motion.span>
      ) : null}
    </AnimatePresence>
  );
}
