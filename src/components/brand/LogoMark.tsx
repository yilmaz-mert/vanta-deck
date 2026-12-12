import { useId } from "react";
import { cn } from "@/lib/utils";

/** Vanta Deck emblem: a "V" cut from a deck of two offset chevrons. */
export function LogoMark({ className }: { className?: string }) {
  const gradientId = useId();
  return (
    <svg viewBox="0 0 24 24" aria-hidden className={cn("size-4 shrink-0", className)}>
      <defs>
        <linearGradient id={gradientId} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="var(--brand)" />
          <stop offset="1" stopColor="var(--brand-alt)" />
        </linearGradient>
      </defs>
      <path d="M4 5.5 12 19.5 20 5.5" fill="none" stroke={`url(#${gradientId})`} strokeWidth={2.75} strokeLinecap="round" strokeLinejoin="round" />
      <path d="M8.5 5.5 12 11.6 15.5 5.5" fill="none" stroke="currentColor" strokeOpacity={0.35} strokeWidth={1.75} strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}
