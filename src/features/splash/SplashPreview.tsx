import * as DialogPrimitive from "@radix-ui/react-dialog";
import { useEffect, useRef, useState } from "react";
import { useT } from "@/i18n";
import type { SplashFinish } from "@/lib/tauri";
import { LEAVE_MS, prepareCard } from "./splash-card";

/** A double click on the button must not close what its first click opened. */
const OPENING_MS = 350;

interface Props {
  finish: SplashFinish;
  /** Must be stable: a new one would start the animation over. */
  onOpenChange: (open: boolean) => void;
}

/**
 * Plays the opening animation over everything in the window, as it looks with
 * the settings in force, and closes by itself; a click or Esc ends it at once.
 * Mount it to play. It plays whenever it is asked for, also with the opening
 * animation turned off or with reduced motion in Windows.
 */
export function SplashPreview({ finish, onOpenChange }: Props) {
  const t = useT().settings.appearance;
  const [openedAt] = useState(() => performance.now());
  const close = () => {
    if (performance.now() - openedAt > OPENING_MS) onOpenChange(false);
  };
  return (
    <DialogPrimitive.Root open onOpenChange={onOpenChange}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="dialog-overlay fixed inset-0 z-[100] bg-scrim/60" />
        <DialogPrimitive.Content aria-describedby={undefined} onClick={close} className="fixed inset-0 z-[100] grid place-items-center outline-none">
          <DialogPrimitive.Title className="sr-only">{t.splash}</DialogPrimitive.Title>
          <Stage finish={finish} onOpenChange={onOpenChange} />
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}

/** Its own component: the portal puts its content in one render later, and the card needs the element to be there. */
function Stage({ finish, onOpenChange }: Props) {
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

  return <div ref={host} />;
}
