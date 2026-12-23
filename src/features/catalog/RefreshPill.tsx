import { AnimatePresence, motion } from "framer-motion";
import { useCatalog } from "@/app/catalog";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { formatCount, useT } from "@/i18n";
import { DUR, EASE_OUT } from "@/lib/motion";

/**
 * How a refresh is going, floating over the grid: the cards stay where they
 * are and stay usable. Its own box is 0 px high and sticks to the window's
 * lower edge, so the page never moves. When the refresh ends well the loader
 * turns into a tick and it says how many games are new, then it goes.
 */
export function RefreshPill() {
  const p = useT().catalog.page;
  const refreshing = useCatalog((s) => s.refreshing);
  const progress = useCatalog((s) => s.progress);
  const added = useCatalog((s) => s.added);
  return (
    <div className="pointer-events-none sticky bottom-11 z-20 flex h-0 justify-center">
      <AnimatePresence>
        {refreshing || added !== null ? (
          <motion.div
            role="status"
            initial={{ opacity: 0, y: 8 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: 4 }}
            transition={{ duration: DUR.base, ease: EASE_OUT }}
            className="flex h-8 max-w-full shrink-0 items-center gap-2.5 rounded-full border border-card-border bg-surface pr-3.5 pl-2.5 text-[12px] whitespace-nowrap text-foreground shadow-float"
          >
            <VantaLoader size={20} done={!refreshing} />
            {refreshing ? (
              <>
                <span>{p.refreshing}</span>
                {progress ? (
                  <span className="flex min-w-0 items-center gap-2.5 text-muted-foreground">
                    <span className="tabular-nums">
                      {progress.index}/{progress.total}
                    </span>
                    <span className="max-w-[180px] truncate">{progress.name}</span>
                  </span>
                ) : null}
              </>
            ) : (
              <span className="tabular-nums">{added ? p.newGames(formatCount(added)) : p.noNewGames}</span>
            )}
          </motion.div>
        ) : null}
      </AnimatePresence>
    </div>
  );
}
