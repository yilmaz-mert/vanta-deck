/**
 * The analysed folder as a map (Step 16): every entry a box as big as its
 * share. A folder's box opens it (the same scan as the list's rows); a file's
 * only tells. Colours are the drive card's: games, Vanta Deck's downloads,
 * everything else neutral; the tone steps with the share, so boxes of one kind
 * still read apart.
 */
import { motion } from "framer-motion";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { formatBytes } from "@/app/library";
import { loadTorrentSettings, useTorrents } from "@/app/torrents";
import { formatCount, useT } from "@/i18n";
import { formatPercent } from "@/lib/format";
import type { FolderEntry, FolderScan } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useSystem } from "./system-store";
import { type MapKind, mapEntries, mapKind, mapTone, squarify } from "./treemap";

/** Box fill by kind and tone (strongest first), its border and the legend's dot. */
const LOOK: Record<MapKind, { fill: readonly [string, string, string]; edge: string; dot: string }> = {
  games: { fill: ["bg-brand/[0.24]", "bg-brand/[0.17]", "bg-brand/[0.11]"], edge: "border-brand/35", dot: "bg-brand" },
  downloads: { fill: ["bg-work-download/[0.22]", "bg-work-download/[0.15]", "bg-work-download/[0.1]"], edge: "border-work-download/35", dot: "bg-work-download" },
  other: { fill: ["bg-foreground/[0.1]", "bg-foreground/[0.065]", "bg-foreground/[0.04]"], edge: "border-hairline-strong", dot: "bg-muted-foreground/75" },
};

/** Room between boxes, px. */
const GAP = 3;

type Box = { entry: FolderEntry | null; bytes: number };

export function FolderMap({ scan, busy, onOpen }: { scan: FolderScan; busy: boolean; onOpen: (path: string) => void }) {
  const t = useT().maintenance.storage;
  const ref = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const games = useSystem((s) => s.games);
  const downloadDir = useTorrents((s) => s.settings?.downloadDir ?? null);

  useEffect(() => loadTorrentSettings(), []);

  // The box is a new element for every folder (it fades in): measure that one.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const read = () => setSize({ w: el.clientWidth, h: el.clientHeight });
    read();
    const observer = new ResizeObserver(read);
    observer.observe(el);
    return () => observer.disconnect();
  }, [scan.path]);

  const gameDirs = (games ?? []).map((g) => g.installDir);
  const { shown, rest } = mapEntries(scan.entries);
  const items: { item: Box; value: number }[] = shown.map((entry) => ({ item: { entry, bytes: entry.bytes }, value: entry.bytes }));
  if (rest) items.push({ item: { entry: null, bytes: rest.bytes }, value: rest.bytes });
  const tiles = squarify(items, size.w, size.h);
  const kinds = new Set(shown.map((e) => mapKind(e, gameDirs, downloadDir)));

  return (
    <div className="mt-3 flex min-h-0 flex-1 flex-col">
      <motion.div
        key={scan.path}
        ref={ref}
        role="group"
        aria-label={t.map.label(scan.path)}
        initial={{ opacity: 0, scale: 0.985 }}
        animate={{ opacity: 1, scale: 1 }}
        transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
        className="relative h-[440px] w-full @5xl:tall:h-auto @5xl:tall:min-h-[360px] @5xl:tall:flex-1"
      >
        {tiles.map(({ item, x, y, w, h }) => {
          const { entry, bytes } = item;
          const kind: MapKind = entry ? mapKind(entry, gameDirs, downloadDir) : "other";
          const share = scan.totalBytes > 0 ? bytes / scan.totalBytes : 0;
          const name = entry ? entry.name : t.map.rest(formatCount(rest?.count ?? 0));
          const open = entry?.isDir === true;
          const label = `${name} · ${formatBytes(bytes)} · ${formatPercent(share)}`;
          const style = { left: x + GAP / 2, top: y + GAP / 2, width: Math.max(0, w - GAP), height: Math.max(0, h - GAP) };
          const look = cn(
            "absolute flex flex-col items-start gap-0.5 overflow-hidden rounded-[6px] border p-2 text-left",
            LOOK[kind].fill[mapTone(share)],
            entry ? LOOK[kind].edge : "border-dashed border-hairline-strong",
          );
          const body = (
            <>
              {w >= 56 && h >= 26 ? (
                <span className={cn("block w-full truncate text-[12px] leading-tight", open ? "font-medium text-foreground" : "text-muted-foreground")}>{name}</span>
              ) : null}
              {w >= 96 && h >= 48 ? (
                <span className="numeric block w-full truncate text-[12px] leading-tight text-muted-foreground">
                  {formatBytes(bytes)}
                  <span className="text-faint"> · {formatPercent(share)}</span>
                </span>
              ) : null}
            </>
          );
          return open && entry ? (
            <button
              key={entry.path}
              type="button"
              disabled={busy}
              title={label}
              aria-label={t.map.open(entry.name, formatBytes(bytes))}
              onClick={() => onOpen(entry.path)}
              style={style}
              className={cn(look, "outline-none transition-colors duration-150 hover:border-foreground/35 focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-default")}
            >
              {body}
            </button>
          ) : (
            <div key={entry?.path ?? "rest"} title={label} style={style} className={look}>
              {body}
            </div>
          );
        })}
      </motion.div>
      <ul className="mt-3 flex flex-wrap items-center gap-x-5 gap-y-1.5 text-[12px] text-muted-foreground">
        {(Object.keys(LOOK) as MapKind[])
          .filter((k) => kinds.has(k))
          .map((k) => (
            <li key={k} className="flex items-center gap-1.5">
              <span aria-hidden className={cn("size-2 rounded-[2px]", LOOK[k].dot)} />
              {t.map[k]}
            </li>
          ))}
        <li className="ml-auto text-faint">{t.map.hint}</li>
      </ul>
    </div>
  );
}
