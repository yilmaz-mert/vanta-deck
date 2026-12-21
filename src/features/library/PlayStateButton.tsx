import { AnimatePresence, motion } from "framer-motion";
import { ChevronDown, CircleDashed } from "lucide-react";
import { useState } from "react";
import { mutateGame } from "@/app/library";
import { PlayStateIcon } from "@/components/game/PlayStateMark";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { useT } from "@/i18n";
import { type Game, ipc, type PlayState } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { DUR, EASE_OUT } from "@/lib/motion";

const STATES: readonly PlayState[] = ["playing", "finished", "dropped"];

/**
 * "Oynuyorum / Bitirdim / Bıraktım" on the game page, beside the favourite
 * star (Step 16.19). Only ever the user's choice: nothing sets it by itself.
 * `labelled`: the page's narrow-window classes, so it folds to its icon with
 * the buttons beside it.
 */
export function PlayStateButton({ game, labelled }: { game: Game; labelled: { button: string; text: string } }) {
  const t = useT().library;
  const p = t.playState;
  const [open, setOpen] = useState(false);
  const state = game.playState;

  const choose = (next: PlayState | null) => {
    setOpen(false);
    if (next !== state) void mutateGame(t.notices.playStateFailed, () => ipc.library.setPlayState(game.id, next));
  };

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button className={labelled.button} aria-label={state ? p.buttonWith(p[state]) : p.button} title={p.button}>
          <span className="grid size-[18px] place-items-center">
            <AnimatePresence initial={false} mode="popLayout">
              <motion.span
                key={state ?? "none"}
                className="grid place-items-center"
                initial={{ opacity: 0, scale: 1.35 }}
                animate={{ opacity: 1, scale: 1 }}
                exit={{ opacity: 0 }}
                transition={{ duration: DUR.base, ease: EASE_OUT }}
              >
                {state ? <PlayStateIcon state={state} /> : <CircleDashed aria-hidden />}
              </motion.span>
            </AnimatePresence>
          </span>
          <span className={labelled.text}>{state ? p[state] : p.none}</span>
          <ChevronDown className={cn("text-faint", labelled.text)} aria-hidden />
        </Button>
      </PopoverTrigger>
      <PopoverContent className="w-[220px] p-1.5">
        {STATES.map((s) => (
          <button
            key={s}
            type="button"
            aria-pressed={state === s}
            onClick={() => choose(s)}
            className={cn(
              "flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-left text-[13px] outline-none hover:bg-elevated focus-visible:ring-2 focus-visible:ring-ring",
              // The chosen one is marked by its row, not by a second tick beside the brush tick.
              state === s ? "bg-elevated font-medium text-foreground" : "text-muted-foreground",
            )}
          >
            <span className="grid w-7 shrink-0 place-items-center">
              <PlayStateIcon state={s} size={20} />
            </span>
            {p[s]}
          </button>
        ))}
        {state ? (
          <>
            <div className="my-1 h-px bg-hairline" />
            <button
              type="button"
              onClick={() => choose(null)}
              className="flex w-full items-center rounded-lg px-2.5 py-2 text-left text-[13px] text-muted-foreground outline-none hover:bg-elevated focus-visible:ring-2 focus-visible:ring-ring"
            >
              {p.clear}
            </button>
          </>
        ) : null}
      </PopoverContent>
    </Popover>
  );
}
