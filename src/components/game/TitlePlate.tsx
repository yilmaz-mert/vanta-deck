/**
 * What stands in for the poster of a film, a series or an anime that has none: one of three quiet tones
 * and a line motif, both from its id, and a small sign of what it is. No letters and no numbers: a wall
 * of initials says less than the name beside it. The games keep their own plate (`CoverPlate`).
 */
import { Clapperboard, Tv } from "lucide-react";
import { Motif, seedOf } from "./GameCover";

/** How much of the text colour lies over the ground: three tones that stay apart in both themes. */
const TONES = [5, 8, 11] as const;

/** The plate alone; its parent is a positioned `@container` (`GameCover`). */
export function TitlePlate({ id, kind }: { id: string; kind: "film" | "series" }) {
  const seed = seedOf(id);
  const Icon = kind === "film" ? Clapperboard : Tv;
  return (
    <div
      aria-hidden
      className="absolute inset-0 flex items-end p-[10%] @max-[5rem]:items-center @max-[5rem]:justify-center @max-[5rem]:p-0"
      style={{ backgroundColor: `color-mix(in srgb, var(--text) ${TONES[seed % 3]}%, var(--ground))` }}
    >
      <svg viewBox="0 0 200 300" preserveAspectRatio="xMidYMid slice" className="absolute inset-0 size-full text-hairline-strong" stroke="currentColor" strokeWidth={1}>
        <Motif variant={(seed >>> 3) % 4} seed={seed} />
      </svg>
      <Icon className="relative size-[clamp(14px,14cqw,22px)] text-faint" strokeWidth={1.5} />
    </div>
  );
}
