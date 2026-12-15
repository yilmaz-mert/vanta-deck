import { cn } from "@/lib/utils";

/**
 * A 1.5 px light that runs along a card's top edge while the card is being
 * measured or scanned (transform only; paused with the window, static under
 * reduced motion). Put it inside a `relative overflow-hidden` card. The clip
 * box is the whole card: on a strip as thin as the light, the browser shrinks
 * the inherited corner radius to the strip's height and the light leaves the card.
 */
export function ScanBeam({ active, className }: { active: boolean; className?: string }) {
  if (!active) return null;
  return (
    <span aria-hidden className={cn("pointer-events-none absolute inset-0 overflow-hidden rounded-[inherit]", className)}>
      <span className="scan-beam absolute top-0 left-0 h-[1.5px] w-2/5 bg-gradient-to-r from-transparent via-brand to-transparent" />
    </span>
  );
}
