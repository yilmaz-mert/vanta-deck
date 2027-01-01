import { cn } from "@/lib/utils";

/** Which parts of a video are here (0–1 each), as thin as the piece map of a download (`PieceMapBar`). What it means is said in words beside it. */
export function ArrivedBar({ parts, muted = false, className }: { parts: readonly (readonly [number, number])[]; muted?: boolean; className?: string }) {
  return (
    <svg aria-hidden viewBox="0 0 1 1" preserveAspectRatio="none" className={cn("block h-[3px] w-full", className)}>
      <rect width={1} height={1} className="fill-track" />
      {parts.map(([from, to]) => (
        <rect key={from} x={from} width={Math.max(0, to - from)} height={1} className={muted ? "fill-muted-foreground" : "fill-work-download"} />
      ))}
    </svg>
  );
}
