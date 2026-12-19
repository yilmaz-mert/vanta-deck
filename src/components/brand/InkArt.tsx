import emptyBackups from "@/assets/ink/empty-backups.png";
import emptyDownloads from "@/assets/ink/empty-downloads.png";
import emptyLibrary from "@/assets/ink/empty-library.png";
import emptyNetwork from "@/assets/ink/empty-network.png";
import ensoOpen from "@/assets/ink/enso-open.png";
import stateDropped from "@/assets/ink/state-dropped.png";
import stateFinished from "@/assets/ink/state-finished.png";
import statePlaying from "@/assets/ink/state-playing.png";
import washSoft from "@/assets/ink/wash-soft.png";
import type { CSSProperties } from "react";
import { cn } from "@/lib/utils";

/**
 * Brush drawings, kept as masks (white ink, alpha = ink): the colour comes from the text colour
 * (`bg-current`), so they follow every theme and palette. Files are 2× their drawn size; the
 * empty-page scenes share one scale, so their ink is equally thick.
 */
export const INK = {
  library: { src: emptyLibrary, w: 622, h: 282 },
  downloads: { src: emptyDownloads, w: 286, h: 210 },
  backups: { src: emptyBackups, w: 262, h: 194 },
  network: { src: emptyNetwork, w: 436, h: 178 },
  ensoOpen: { src: ensoOpen, w: 512, h: 512 },
  washSoft: { src: washSoft, w: 640, h: 259 },
  // Game status marks (Step 16.19), drawn at about 20 px: a brush tick, a broken stroke, a drop.
  stateFinished: { src: stateFinished, w: 96, h: 96 },
  stateDropped: { src: stateDropped, w: 120, h: 60 },
  statePlaying: { src: statePlaying, w: 96, h: 96 },
} as const;

export type InkName = keyof typeof INK;

/** At its drawn size (half the file), or as wide as `width` with the same proportions. */
export function InkArt({ name, width, className }: { name: InkName; width?: number | undefined; className?: string | undefined }) {
  const art = INK[name];
  const w = width ?? art.w / 2;
  const style: CSSProperties = {
    width: w,
    height: Math.round((art.h / art.w) * w),
    maskImage: `url(${art.src})`,
    WebkitMaskImage: `url(${art.src})`,
    maskSize: "contain",
    WebkitMaskSize: "contain",
    maskRepeat: "no-repeat",
    WebkitMaskRepeat: "no-repeat",
    maskPosition: "center",
    WebkitMaskPosition: "center",
  };
  return <div aria-hidden className={cn("shrink-0 bg-current", className)} style={style} />;
}

/** A wash that fills its box (stretched), for an area without a picture of its own. */
export function InkWash({ className }: { className?: string }) {
  const url = `url(${INK.washSoft.src})`;
  const style: CSSProperties = { maskImage: url, WebkitMaskImage: url, maskSize: "100% 100%", WebkitMaskSize: "100% 100%" };
  return <div aria-hidden className={cn("bg-current", className)} style={style} />;
}
