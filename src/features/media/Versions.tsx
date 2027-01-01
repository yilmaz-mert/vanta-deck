import { FolderOpen, Pencil, Play } from "lucide-react";
import type { ReactNode } from "react";
import { revealFile } from "@/app/media";
import { usePlayer, useWatching, watch } from "@/app/player";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { intlTag, type Messages, useT } from "@/i18n";
import { Dotted } from "@/i18n/rich";
import { formatClock, formatEta, formatSize } from "@/lib/format";
import type { TrackLanguage, Version } from "@/lib/tauri";
import { useSteady } from "@/lib/use-steady";
import { cn } from "@/lib/utils";
import { languagesOf, qualityOf } from "./media-view";

export const canOpenVersion = ({ state }: Pick<Version, "state">): boolean => state === "ready" || state === "arriving";

/** `İzlendi`, `18 dk kaldı`, `İniyor`…; of a whole file nobody began: nothing. */
export function versionState(version: Version, m: Messages): string | null {
  const { state, position, duration, watched } = version;
  // What was seen stays seen without its file.
  if (state === "gone" && watched) return m.media.episode.watched;
  if (state !== "ready") return m.media.version.state[state];
  if (position !== null) return duration === null ? m.player.card.leftAt(formatClock(position)) : m.media.left(formatEta(Math.max(0, duration - position)));
  return watched ? m.media.episode.watched : null;
}

/** Opens one file where it was left. The same width with and without words beside it. */
export function PlayIcon({ version, label, quiet = false }: { version: Version; label: string; /** One of many in a list. */ quiet?: boolean }) {
  const canWatch = useWatching();
  const m = useT().media;
  const busy = useSteady(usePlayer((s) => s.opening?.id === version.fileId || s.state?.preparing === version.fileId));
  if (canWatch === false) return null;
  const words = version.position === null ? m.page.watch : m.page.goOn;
  return (
    <Button size="icon" variant={quiet ? "ghost" : "secondary"} aria-label={`${label}: ${words}`} title={words} disabled={canWatch === null || !canOpenVersion(version)} onClick={() => void watch({ download: { kind: "hash", id: version.pack }, id: version.fileId })}>
      {busy ? <VantaLoader size={16} tone="mono" /> : <Play />}
    </Button>
  );
}

function Languages({ term, languages }: { term: string; languages: readonly TrackLanguage[] }) {
  const v = useT().media.version;
  const from = languages[0]?.from;
  return (
    <span className="min-w-0">
      <span className="text-faint">{term}: </span>
      {from === undefined ? (
        <span className="text-faint">{v.unsaid}</span>
      ) : (
        <>
          {languagesOf(languages, intlTag())}
          <span className="text-faint"> ({v.from[from]})</span>
        </>
      )}
    </span>
  );
}

/** The files of a film, or of one episode. */
export function VersionList({ versions, label, chosen = null, onPlace, className }: { versions: readonly Version[]; label: string; chosen?: string | null; onPlace: (version: Version) => void; className?: string }) {
  return (
    <ul aria-label={label} className={cn("divide-y divide-hairline", className)}>
      {versions.map((version) => (
        <VersionRow key={version.fileId} version={version} chosen={versions.length > 1 && version.fileId === chosen} onPlace={onPlace} />
      ))}
    </ul>
  );
}

function VersionRow({ version, chosen, onPlace }: { version: Version; chosen: boolean; onPlace: (version: Version) => void }) {
  const m = useT();
  const v = m.media.version;
  const quality = qualityOf(version) ?? v.unknown;
  const state = versionState(version, m);
  return (
    <li className="flex items-start gap-3 py-3">
      <div className="min-w-0 flex-1 text-[12px] leading-5 text-muted-foreground">
        <p className="flex items-baseline gap-3 text-[13px]">
          <span className={cn("shrink-0", chosen ? "font-medium text-foreground" : "text-foreground")}>{quality}</span>
          <span className="numeric shrink-0 text-[12px]">{formatSize(version.bytes)}</span>
          {state === null ? null : (
            <span className="min-w-0 truncate text-[12px] tabular-nums">
              <Dotted text={state} />
            </span>
          )}
        </p>
        <p className="mt-0.5 flex flex-wrap gap-x-5 text-pretty">
          <Languages term={v.audio} languages={version.audio} />
          <Languages term={v.subtitles} languages={version.subtitles} />
        </p>
        <p className="numeric mt-0.5 truncate text-[11px] text-faint select-text" title={version.fileName}>
          {version.fileName}
        </p>
      </div>
      <FileButtons version={version} label={`${quality}, ${version.fileName}`} onPlace={onPlace} />
    </li>
  );
}

export function FileButtons({ version, label, onPlace, children }: { version: Version; label: string; /** Instead of `children` that ask the same. */ onPlace?: (version: Version) => void; children?: ReactNode }) {
  const m = useT().media;
  const p = m.page;
  const there = version.state !== "gone" && version.state !== "away";
  return (
    <div className="flex shrink-0 items-center gap-2">
      {children}
      {onPlace === undefined ? null : (
        <Button size="icon" variant="ghost" aria-label={`${label}: ${m.unplaced.change}`} title={m.unplaced.change} onClick={() => onPlace(version)}>
          <Pencil />
        </Button>
      )}
      <Button size="icon" variant="ghost" aria-label={`${label}: ${p.reveal}`} title={p.reveal} disabled={!there} onClick={() => void revealFile(version.fileId)}>
        <FolderOpen />
      </Button>
      <PlayIcon version={version} label={label} />
    </div>
  );
}
