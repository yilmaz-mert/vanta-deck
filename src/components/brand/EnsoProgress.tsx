import type { ReactNode } from "react";
import ensoOpen from "@/assets/ink/enso-open.png";
import { useMotionGate } from "@/lib/motion";
import { cn } from "@/lib/utils";

/**
 * The big ensō as the progress of a long, one-time job: it lies pale on the paper and is painted the
 * way the brush once went, from the round head at 12 o'clock counter-clockwise to the thin tail. The
 * picture stays the mask; a guide under it opens with `stroke-dashoffset`, as in `VantaLoader`. The
 * accent drop in the gap is the work going on (`.ink-live`, as in the logo).
 */

/** Side of the picture, and of the viewBox. */
const BOX = 512;
/** Just before the head and just past the tail, in degrees (0 = 3 o'clock, clockwise). */
const HEAD = 280;
const TAIL = -62;
/** The drop, in the middle of the gap. */
const DROP = { x: 324, y: 60, r: 25 };
/**
 * The guide is a brush, not a pen: hairs side by side over the ring's whole width, the outer ones
 * trailing, so the front of the ink is as ragged as the ring's own ends. `lag`: thousandths of the ring.
 */
const HAIR = 4;
const HAIRS = [27, 22, 24, 17, 13, 14, 10, 5, 6, 8, 4, 1, 0, 2, 7, 5, 9, 14, 12, 18, 25, 21].map((lag, i) => ({ path: arc(168 + i * HAIR), lag: lag / 1000 }));

function arc(r: number): string {
  const at = (deg: number) => {
    const a = (deg * Math.PI) / 180;
    return `${(BOX / 2 + r * Math.cos(a)).toFixed(2)} ${(BOX / 2 + r * Math.sin(a)).toFixed(2)}`;
  };
  return `M${at(HEAD)}A${r} ${r} 0 1 0 ${at(TAIL)}`;
}

/** `value` 0–1; `null` = nobody knows how far: only the pale ring and the drop. `children` stand in the middle. */
export function EnsoProgress({ value, label, size = 220, children }: { value: number | null; label: string; size?: number; children?: ReactNode }) {
  const { canAnimate } = useMotionGate();
  const share = Math.min(1, Math.max(0, value ?? 0));
  const scale = size / BOX;
  return (
    <div className="relative shrink-0" style={{ width: size, height: size }}>
      {/* No frame in contrast themes: that one is for bars. The ring takes the system's colours (`data-ink`, index.css). */}
      <div
        role="progressbar"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={value === null ? undefined : Math.floor(share * 100)}
        className="absolute inset-0 border-none!"
      >
        <svg aria-hidden viewBox={`0 0 ${BOX} ${BOX}`} className="size-full" fill="none">
          <mask id="enso-progress" maskUnits="userSpaceOnUse" x={0} y={0} width={BOX} height={BOX}>
            <image href={ensoOpen} width={BOX} height={BOX} />
          </mask>
          <g data-ink="progress" mask="url(#enso-progress)" className="stroke-(--ink-stroke)" strokeWidth={HAIR + 1} strokeLinecap="round">
            <rect width={BOX} height={BOX} stroke="none" className="fill-foreground ink-awai" />
            {HAIRS.map(({ path, lag }) => (
              <path
                key={path}
                d={path}
                pathLength={1}
                strokeDasharray="1 2"
                className={cn(canAnimate && "transition-[stroke-dashoffset] duration-1000 ease-linear")}
                style={{ strokeDashoffset: share === 1 ? 0 : Math.min(1, 1 - share + lag) }}
              />
            ))}
          </g>
        </svg>
        <span
          className="ink-live absolute"
          style={{ left: (DROP.x - DROP.r) * scale, top: (DROP.y - DROP.r) * scale, width: DROP.r * 2 * scale, height: DROP.r * 2 * scale }}
        >
          <span className="ink-ring absolute inset-0 rounded-full border border-(--ink-dot)" />
          <span data-fill className="ink-dot absolute inset-0 rounded-full bg-(--ink-dot)" />
        </span>
      </div>
      <div className="absolute inset-0 grid place-items-center">{children}</div>
    </div>
  );
}
