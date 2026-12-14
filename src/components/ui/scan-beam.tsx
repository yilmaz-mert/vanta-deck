import { cn } from "@/lib/utils";

/**
 * A 1.5 px light that runs along a card's top edge while the card is being
 * measured or scanned (transform only; paused with the window, static under
 * reduced motion). Put it inside a `relative` card.
 */
export function ScanBeam({ active, className }: { active: boolean; className?: string }) {
  if (!active) return null;
  return (
    <span aria-hidden className={cn("pointer-events-none absolute inset-x-0 top-0 h-[1.5px] overflow-hidden rounded-t-[inherit]", className)}>
      <span className="scan-beam absolute inset-y-0 left-0 w-2/5 bg-gradient-to-r from-transparent via-brand to-transparent" />
    </span>
  );
}
