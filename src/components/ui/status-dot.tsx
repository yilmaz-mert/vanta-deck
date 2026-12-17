import { cn } from "@/lib/utils";

const TONES = {
  ok: "bg-foreground/85",
  idle: "border-[1.5px] border-faint",
  warn: "bg-warning",
  error: "bg-destructive",
} as const;

export type StatusTone = keyof typeof TONES;

/**
 * Decorative state dot; always pair it with a text label. Its shape speaks
 * before its colour: a drop of ink = fine, an empty ring = at rest. Only what
 * needs the user has a colour.
 */
export function StatusDot({ tone, className }: { tone: StatusTone; className?: string }) {
  return <span aria-hidden className={cn("inline-block size-2 shrink-0 rounded-full", TONES[tone], className)} />;
}
