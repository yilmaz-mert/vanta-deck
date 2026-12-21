import emptyBackups from "@/assets/ink/empty-backups.png";
import emptyDownloads from "@/assets/ink/empty-downloads.png";
import emptyLibrary from "@/assets/ink/empty-library.png";
import emptyNetwork from "@/assets/ink/empty-network.png";
import ensoOpen from "@/assets/ink/enso-open.png";
import stateDropped from "@/assets/ink/state-dropped.png";
import stateFinished from "@/assets/ink/state-finished.png";
import statePlaying from "@/assets/ink/state-playing.png";
import washSoft from "@/assets/ink/wash-soft.png";
import noticeDrop from "@/assets/ink/notice-drop.png";
import errorBlot from "@/assets/ink/error-blot.png";
import strokeWet from "@/assets/ink/stroke-wet.png";
import strokeDry from "@/assets/ink/stroke-dry.png";
import tabWashA from "@/assets/ink/tab-wash-a.png";
import tabWashB from "@/assets/ink/tab-wash-b.png";
import emptyLibraryWet from "@/assets/ink/empty-library-wet.png";
import emptyDownloadsWet from "@/assets/ink/empty-downloads-wet.png";
import emptyBackupsWet from "@/assets/ink/empty-backups-wet.png";
import emptyNetworkWet from "@/assets/ink/empty-network-wet.png";
import errorBlotWet from "@/assets/ink/error-blot-wet.png";
import ensoOpenWet from "@/assets/ink/enso-open-wet.png";
import washiEdge from "@/assets/ink/washi-edge.png";
import { useEffect, useState, type CSSProperties } from "react";
import { useMotionGate } from "@/lib/motion";
import { cn } from "@/lib/utils";

/**
 * Brush drawings, kept as masks (white ink, alpha = ink): the colour comes from the text colour
 * (`bg-current`), so they follow every theme and palette. Files are 2× their drawn size; the
 * empty-page scenes share one scale, so their ink is equally thick.
 */
const INK = {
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
  // Step 16.23: the title-bar notice drop, the error-page blot, and the two brush strokes the sidebar
  // draws with (wet = the menu and downloads, dry = installs).
  noticeDrop: { src: noticeDrop, w: 64, h: 104 },
  errorBlot: { src: errorBlot, w: 320, h: 159 },
  strokeWet: { src: strokeWet, w: 440, h: 62 },
  strokeDry: { src: strokeDry, w: 440, h: 63 },
  // The pale wash under a page's selected tab (`TabStrip`): two shapes, so a change crossfades two stains.
  tabWashA: { src: tabWashA, w: 360, h: 104 },
  tabWashB: { src: tabWashB, w: 360, h: 104 },
} as const;

export type InkName = keyof typeof INK;

/**
 * The same drawings still wet (`pnpm ink:wet`): swollen a little into the paper, with a grainy rim.
 * Half the size of the dry file; stretched over the dry drawing's box.
 */
const WET: Partial<Record<InkName, { src: string; w: number; h: number }>> = {
  library: { src: emptyLibraryWet, w: 311, h: 141 },
  downloads: { src: emptyDownloadsWet, w: 143, h: 105 },
  backups: { src: emptyBackupsWet, w: 131, h: 97 },
  network: { src: emptyNetworkWet, w: 218, h: 89 },
  errorBlot: { src: errorBlotWet, w: 160, h: 79 },
  ensoOpen: { src: ensoOpenWet, w: 256, h: 256 },
};

/** Drawings that have already dried this session: each dries once, the first time it shows. */
const dried = new Set<InkName>();

const masked = (src: string, size: string): CSSProperties => ({
  maskImage: `url(${src})`,
  WebkitMaskImage: `url(${src})`,
  maskSize: size,
  WebkitMaskSize: size,
  maskRepeat: "no-repeat",
  WebkitMaskRepeat: "no-repeat",
  maskPosition: "center",
  WebkitMaskPosition: "center",
});

/** The drawing as a CSS image, for `SlidePill`'s `mask`. */
export const inkUrl = (name: InkName) => `url(${INK[name].src})`;

/** A mask that fills its box (stretched), for an element painted with `bg-current` or a tone. */
export function inkMask(name: InkName): CSSProperties {
  const url = inkUrl(name);
  return { maskImage: url, WebkitMaskImage: url, maskSize: "100% 100%", WebkitMaskSize: "100% 100%", maskRepeat: "no-repeat", WebkitMaskRepeat: "no-repeat" };
}

/**
 * At its drawn size (half the file), or as wide as `width` with the same proportions.
 *
 * `settle`: the first time this drawing shows in a session, it starts wet and dries in 1.1 s (the
 * wet layer only fades: `.ink-drying` in `index.css`). Not with reduced motion or a hidden window
 * (it is simply dry), and contrast themes hide the wet layer. The box is the same either way.
 */
export function InkArt({
  name,
  width,
  className,
  settle = false,
}: {
  name: InkName;
  width?: number | undefined;
  className?: string | undefined;
  settle?: boolean;
}) {
  const art = INK[name];
  const w = width ?? art.w / 2;
  const h = Math.round((art.h / art.w) * w);
  const wet = settle ? WET[name] : undefined;
  const { canAnimate } = useMotionGate();
  const [drying, setDrying] = useState(() => wet !== undefined && canAnimate && !dried.has(name));
  useEffect(() => {
    if (wet) dried.add(name);
  }, [wet, name]);

  if (!wet) {
    return <div aria-hidden data-ink="art" className={cn("shrink-0 bg-current", className)} style={{ width: w, height: h, ...masked(art.src, "contain") }} />;
  }
  // One frame whether or not it is drying, so the dry drawing never remounts when the wet one leaves.
  return (
    <div aria-hidden className={cn("relative shrink-0", className)} style={{ width: w, height: h }}>
      <div data-ink="art" className="size-full bg-current" style={masked(art.src, "contain")} />
      {drying ? (
        <div
          data-ink="wet"
          className="ink-drying absolute inset-0 bg-current"
          style={masked(wet.src, "100% 100%")}
          onAnimationEnd={() => setDrying(false)}
        />
      ) : null}
    </div>
  );
}

/**
 * The bottom of a cover picture as torn washi (`pnpm ink:edge`), under a soft fade to half: the
 * fade, intersected with the paper (everything above the edge, plus the edge itself). Still.
 */
const EDGE = { src: washiEdge, w: 1600, h: 48 };
export const tornEdge: CSSProperties = {
  maskImage: `linear-gradient(#000 50%, rgb(0 0 0 / 0.5)), url(${EDGE.src}), linear-gradient(#000 0 0)`,
  maskPosition: "top, bottom, top",
  // Shown 1:1; the solid part stops 1 px into the edge so no seam shows between them.
  maskSize: `100% 100%, ${EDGE.w}px ${EDGE.h}px, 100% calc(100% - ${EDGE.h - 1}px)`,
  maskRepeat: "no-repeat, repeat-x, no-repeat",
  maskComposite: "intersect, add, add",
};

/** A wash that fills its box (stretched), for an area without a picture of its own. */
export function InkWash({ className }: { className?: string }) {
  const url = `url(${INK.washSoft.src})`;
  const style: CSSProperties = { maskImage: url, WebkitMaskImage: url, maskSize: "100% 100%", WebkitMaskSize: "100% 100%" };
  return <div aria-hidden data-ink="wash" className={cn("bg-current", className)} style={style} />;
}
