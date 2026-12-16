import * as DialogPrimitive from "@radix-ui/react-dialog";
import { useEffect, useRef } from "react";
import { useT } from "@/i18n";
import type { SplashFinish } from "@/lib/tauri";
import { LEAVE_MS, prepareCard } from "./splash-card";

/**
 * Plays the opening animation over the window, as it looks with the settings
 * in force, and closes by itself; a click or Esc ends it at once. Mount it to
 * play. `onOpenChange` must be stable: a new one would start it over.
 */
export function SplashPreview({ finish, onOpenChange }: { finish: SplashFinish; onOpenChange: (open: boolean) => void }) {
  const t = useT().settings.appearance;
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const box = host.current;
    if (!box) return;
    let gone = false;
    let stop = () => {};
    let timer = 0;
    prepareCard(box, finish)
      .then((card) => {
        if (gone) return;
        stop = card.play(() => {
          card.leave();
          timer = window.setTimeout(() => onOpenChange(false), LEAVE_MS);
        });
      })
      .catch((e: unknown) => {
        console.error("preview failed", e);
        if (!gone) onOpenChange(false);
      });
    return () => {
      gone = true;
      stop();
      clearTimeout(timer);
      box.replaceChildren();
    };
  }, [finish, onOpenChange]);

  return (
    <DialogPrimitive.Root open onOpenChange={onOpenChange}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="dialog-overlay fixed inset-0 z-[60] bg-scrim/60" />
        <DialogPrimitive.Content aria-describedby={undefined} onClick={() => onOpenChange(false)} className="fixed inset-0 z-[60] grid place-items-center outline-none">
          <DialogPrimitive.Title className="sr-only">{t.splash}</DialogPrimitive.Title>
          <div ref={host} />
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}
