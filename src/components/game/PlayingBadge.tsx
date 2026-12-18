import type { ReactNode } from "react";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";

/**
 * Live "Oynanıyor" marker: pulsing accent dot + label (+ optional live clock).
 * `onImage`: it sits on a cover, whose colours no theme knows: dark glass and
 * white text in every theme (like the screenshot counters). Elsewhere it takes
 * the theme's text on a light accent tint, as the large one does.
 */
export function PlayingBadge({
  size = "sm",
  onImage = false,
  className,
  children,
}: {
  size?: "sm" | "lg";
  onImage?: boolean;
  className?: string;
  /** Extra content after the label, e.g. a `SessionClock`. */
  children?: ReactNode;
}) {
  const t = useT().library;
  return (
    <span
      className={cn(
        "inline-flex items-center rounded-md border font-medium",
        onImage ? "border-white/20 bg-black/60 text-white backdrop-blur-sm" : "border-brand/35 bg-brand/[0.08] text-foreground",
        size === "sm" ? "h-6 gap-1.5 px-2 text-[11px]" : "h-10 gap-2.5 rounded-lg px-4 text-[13px]",
        className,
      )}
    >
      <span aria-hidden className={cn("live-dot rounded-full bg-brand", size === "sm" ? "size-1.5" : "size-2")} />
      {size === "sm" ? t.playing : t.playingLong}
      {children}
    </span>
  );
}
