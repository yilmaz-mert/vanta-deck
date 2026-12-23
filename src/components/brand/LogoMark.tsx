import dot20 from "@/assets/logo/dot-20.png";
import dot24 from "@/assets/logo/dot-24.png";
import dot28 from "@/assets/logo/dot-28.png";
import ring20 from "@/assets/logo/ring-20.png";
import ring24 from "@/assets/logo/ring-24.png";
import ring28 from "@/assets/logo/ring-28.png";
import { brushGeometry } from "@/lib/brush";
import { cn } from "@/lib/utils";

const MASKS = {
  20: { ring: ring20, dot: dot20 },
  24: { ring: ring24, dot: dot24 },
  28: { ring: ring28, dot: dot28 },
};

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
 * Vanta Deck's mark: the app icon's brush ring and drop in the theme's colours, from alpha masks drawn
 * for each size (`pnpm logo:masks`), so the curves stay smooth on a 100 % screen. `live`: the dot
 * breathes lightly and a thin ring leaves it (`.ink-live`, paused with the window).
 */
export function LogoMark({ size = 24, live = false, className }: { size?: keyof typeof MASKS; live?: boolean; className?: string }) {
  const { ring, dot } = MASKS[size];
  const g = brushGeometry(size);
  const [x, y] = g.dotPoint;

  return (
    <span aria-hidden style={{ width: size, height: size }} className={cn("relative inline-block shrink-0", className)}>
      <span data-ink="art" className="absolute inset-0" style={{ ...maskStyle(ring), backgroundColor: "var(--ink-stroke)" }} />
      <span className={cn("absolute inset-0", live && "ink-live")}>
        {live ? (
          <span
            className="ink-ring absolute rounded-full border"
            style={{ left: x - g.dot, top: y - g.dot, width: g.dot * 2, height: g.dot * 2, borderColor: "var(--ink-dot)", transformOrigin: "center" }}
          />
        ) : null}
        <span
          data-ink="art"
          className="ink-dot absolute inset-0"
          style={{ ...maskStyle(dot), backgroundColor: "var(--ink-dot)", transformOrigin: `${x}px ${y}px` }}
        />
      </span>
    </span>
  );
}
