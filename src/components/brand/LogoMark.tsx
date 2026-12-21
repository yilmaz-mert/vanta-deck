import logoDotMask from "@/assets/logo-dot-mask.png";
import logoRingMask from "@/assets/logo-ring-mask.png";
import { brushGeometry } from "@/lib/brush";
import { cn } from "@/lib/utils";

const maskStyle = (url: string) => ({
  WebkitMaskImage: `url(${url})`,
  maskImage: `url(${url})`,
  WebkitMaskRepeat: "no-repeat",
  maskRepeat: "no-repeat",
  WebkitMaskPosition: "center",
  maskPosition: "center",
  WebkitMaskSize: "contain",
  maskSize: "contain",
});

/**
 * Vanta Deck's mark: at `<= 32 px` uses two-step Lanczos supersampled alpha
 * masks (`1024 -> 256 -> 128`) so curves stay silky on 1x DPI Windows; above
 * `32 px` uses the pure 14-cubic vector outline. `live`: the dot breathes
 * lightly (`.ink-live`, paused with the window).
 */
export function LogoMark({ size = 24, live = false, className }: { size?: number; live?: boolean; className?: string }) {
  if (size <= 32) {
    return (
      <span
        aria-hidden
        style={{ width: size, height: size }}
        className={cn("relative inline-block shrink-0", className)}
      >
        <span
          data-ink="art"
          className="absolute inset-0"
          style={{ ...maskStyle(logoRingMask), backgroundColor: "var(--ink-stroke)" }}
        />
        <span
          data-ink="art"
          className={cn("absolute inset-0", live && "ink-live")}
          style={{
            ...maskStyle(logoDotMask),
            backgroundColor: "var(--ink-dot)",
            transformOrigin: "72.627% 27.373%",
          }}
        />
      </span>
    );
  }

  const g = brushGeometry(size);

  return (
    <svg aria-hidden width={size} height={size} viewBox={`0 0 ${g.size} ${g.size}`} className={cn("shrink-0 overflow-visible", className)}>
      <path d={g.body} style={{ fill: "var(--ink-stroke)" }} />
      {/* Its own origin at the dot's centre: the breath scales about (0, 0). */}
      <g
        transform={`translate(${g.dotPoint[0]} ${g.dotPoint[1]})`}
        className={live ? "ink-live" : undefined}
        style={{ fill: "var(--ink-dot)", stroke: "var(--ink-dot)" }}
      >
        {live ? <circle className="ink-ring" r={g.dot} fill="none" strokeWidth={1} /> : null}
        <circle className="ink-dot" r={g.dot} stroke="none" />
      </g>
    </svg>
  );
}
