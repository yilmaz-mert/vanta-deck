import type { CSSProperties } from "react";
import { cn } from "@/lib/utils";
import logoMaskUrl from "./logo-mark-mask.png";

const MASK_STYLE: CSSProperties = {
  WebkitMaskImage: `url(${logoMaskUrl})`,
  maskImage: `url(${logoMaskUrl})`,
  WebkitMaskRepeat: "no-repeat",
  maskRepeat: "no-repeat",
  WebkitMaskPosition: "center",
  maskPosition: "center",
  WebkitMaskSize: "contain",
  maskSize: "contain",
};

/**
 * Vanta Deck emblem: Command Orbit rendered via a 1024→128 Lanczos-supersampled
 * alpha mask + `bg-current`, keeping outer edges smooth at 16–24 px across all
 * DPI scales while inheriting the active theme's font color.
 */
export function LogoMark({ className }: { className?: string }) {
  return <span aria-hidden style={MASK_STYLE} className={cn("inline-block size-4 shrink-0 bg-current", className)} />;
}
