import { type RefObject, useLayoutEffect } from "react";
import { stageOf } from "@/lib/accent-space";
import { gameAccent } from "@/lib/game-tone";
import { isHexColor, paintAccent } from "@/lib/palette";

/** What painting a page with a game's tone sets on it, besides `data-palette` and `data-paper`. */
const PAINTED = ["--brand", "--brand-strong", "--brand-strong-hover", "--brand-control", "--primary-foreground", "--work-download", "--game-accent"];

/**
 * Paints `ref`'s element (a game's page) with the game's tone as its accent
 * (`gameAccent`), following the theme on <html>: palette, paper and the
 * picked accent. The element carries the palette itself, so its tokens and
 * the shadcn aliases (`--primary`, `--ring`) resolve to the game's tones; a
 * page that keeps the app's accent carries nothing and inherits it. The glow
 * (`game-ambient`) reads `--game-accent`. Colours change at once, never fade.
 */
export function useGameTone(ref: RefObject<HTMLElement | null>, tone: string | null) {
  useLayoutEffect(() => {
    const page = ref.current;
    if (!page) return;
    const root = document.documentElement;
    const clear = () => {
      delete page.dataset.palette;
      page.removeAttribute("data-paper");
      for (const name of PAINTED) page.style.removeProperty(name);
    };
    const paint = () => {
      clear();
      if (!tone || !root.dataset.palette) return;
      page.dataset.palette = root.dataset.palette;
      page.toggleAttribute("data-paper", root.hasAttribute("data-paper"));
      const style = getComputedStyle(page);
      const token = (name: string) => style.getPropertyValue(name).trim();
      const dark = style.colorScheme === "dark";
      const accent = gameAccent(
        tone,
        stageOf({
          surfaces: ["--canvas", "--surface", "--elevated"].map(token).filter(isHexColor),
          dark,
          warning: token("--warning"),
          destructive: token("--destructive"),
          own: token("--brand"),
        }),
      );
      if (accent === null) return clear();
      paintAccent(page, accent, dark);
      page.style.setProperty("--game-accent", accent);
    };
    paint();
    // A new palette, paper or picked accent on <html> (`appearance.ts`).
    const watch = new MutationObserver(paint);
    watch.observe(root, { attributes: true, attributeFilter: ["data-palette", "data-paper", "style"] });
    return () => {
      watch.disconnect();
      clear();
    };
  }, [ref, tone]);
}
