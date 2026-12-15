import type { ReactNode } from "react";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";

/** Live "Oynanıyor" marker: pulsing cyan dot + label (+ optional live clock). */
export function PlayingBadge({
  size = "sm",
  className,
  children,
}: {
  size?: "sm" | "lg";
  className?: string;
  /** Extra content after the label, e.g. a `SessionClock`. */
  children?: ReactNode;
}) {
  const t = useT().library;
  return (
    <span
      className={cn(
        "inline-flex items-center rounded-md border border-brand-alt/30 font-medium text-foreground",
        size === "sm" ? "h-6 gap-1.5 bg-scrim px-2 text-[11px] backdrop-blur-sm" : "h-10 gap-2.5 rounded-lg bg-brand-alt/[0.08] px-4 text-[13px]",
        className,
      )}
    >
      <span aria-hidden className={cn("live-dot rounded-full bg-brand-alt", size === "sm" ? "size-1.5" : "size-2")} />
      {size === "sm" ? t.playing : t.playingLong}
      {children}
    </span>
  );
}
