import { inkMask } from "@/components/brand/InkArt";
import { useT } from "@/i18n";
import type { Season } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { type Ink, joined, seasonLine, type Stretch, strip } from "./media-view";

const TONE: Record<Ink, string> = { watched: "ink-koi", here: "ink-usu", away: "ink-awai", ahead: "ink-kasumi" };
/** The drawn stroke thins out towards its end: what lies past the edge is that end, so the last episode has ink too. */
const STROKE = { ...inkMask("shelfStroke"), maskSize: "150% 100%", WebkitMaskSize: "150% 100%" };

/**
 * A season as one brush stroke, the scroll that unrolls: every episode as long
 * as it runs. Dark where it was watched, paler where it is here, a breath of
 * ink where it is not, and blank paper where it is not out yet. The same is
 * said in words above it and in the list below.
 */
export function SeasonStrip({ season, next, now }: { season: Season; next: string | null; now: number }) {
  const m = useT();
  const all = strip(season, now);
  const { stretches, many } = joined(all);
  const at = next === null ? -1 : season.episodes.findIndex((e) => e.versions.some((v) => v.fileId === next));
  return (
    <div role="img" aria-label={`${m.media.season.strip}: ${seasonLine(season, m)}`} className="px-5 pt-2 pb-4">
      <div className="flex h-[22px] gap-[3px] overflow-hidden" style={STROKE}>
        {stretches.map((part) => (
          <span key={part.key} className="relative min-w-0" style={{ flex: `${part.length} 1 0%` }}>
            {/* Side by side: one over the other would be darker than what was watched. */}
            <span className={cn("absolute inset-y-0 right-0 bg-foreground", TONE[part.ink])} style={{ left: `${part.begun * 100}%` }} />
            {part.begun > 0 ? <span className="absolute inset-y-0 left-0 bg-foreground ink-koi" style={{ width: `${part.begun * 100}%` }} /> : null}
          </span>
        ))}
      </div>
      {many ? (
        <Ends all={all} at={at} />
      ) : (
        <div className="mt-1.5 flex gap-[3px]">
          {all.map((part, i) => (
            <span key={part.key} className={cn("numeric min-w-0 overflow-hidden text-center text-[11px]", i === at ? "font-medium text-foreground" : "text-faint")} style={{ flex: `${part.length} 1 0%` }}>
              {part.number}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

/** Too many to number: the first, the last, and the next one where it stands, unless that is beside one of them. */
function Ends({ all, at }: { all: readonly Stretch[]; at: number }) {
  const length = (parts: readonly Stretch[]) => parts.reduce((sum, part) => sum + part.length, 0);
  const share = at < 0 ? null : length(all.slice(0, at)) / length(all);
  return (
    <div className="numeric relative mt-1.5 flex justify-between text-[11px] text-faint">
      <span className={at === 0 ? "font-medium text-foreground" : undefined}>{share !== null && at > 0 && share < 0.06 ? "" : all[0]?.number}</span>
      {share === null || at === 0 || at === all.length - 1 ? null : (
        <span className="absolute -translate-x-1/2 font-medium text-foreground" style={{ left: `clamp(12px, ${share * 100}%, calc(100% - 12px))` }}>
          {all[at]?.number}
        </span>
      )}
      <span className={at === all.length - 1 ? "font-medium text-foreground" : undefined}>{share !== null && at < all.length - 1 && share > 0.94 ? "" : all.at(-1)?.number}</span>
    </div>
  );
}
