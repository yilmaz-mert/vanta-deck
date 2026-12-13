import { cn } from "@/lib/utils";

/** Vanta Deck emblem: Command Orbit — kinetic open ring with floating orb in current font color. */
export function LogoMark({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden className={cn("size-4 shrink-0", className)}>
      <path
        d="M11.4 3.4A8.6 8.6 0 1 0 20.6 12.6"
        fill="none"
        stroke="currentColor"
        strokeWidth={2.8}
        strokeLinecap="round"
      />
      <circle cx="17.6" cy="6.4" r="2.5" fill="currentColor" />
    </svg>
  );
}
