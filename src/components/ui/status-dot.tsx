import { cn } from "@/lib/utils";

const TONES = {
  ok: "bg-brand-alt ring-[3px] ring-brand-alt/15",
  warn: "bg-amber-400 ring-[3px] ring-amber-400/15",
  idle: "bg-faint",
} as const;

export type StatusTone = keyof typeof TONES;

/** Decorative state dot; always pair it with a text label. */
export function StatusDot({ tone, className }: { tone: StatusTone; className?: string }) {
  return <span aria-hidden className={cn("inline-block size-1.5 shrink-0 rounded-full", TONES[tone], className)} />;
}
