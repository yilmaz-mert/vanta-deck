/**
 * The analysed folder as a map (Step 16.5, calm and nested in 16.10): every
 * entry a box as big as its share. Boxes are neutral; the kind (a game,
 * Vanta Deck's downloads, anything else) is a small mark beside the name, and
 * the label grows with the box. A folder that takes a big part of the map
 * opens up inside it: a header (its single-child folders folded,
 * "SteamLibrary › steamapps › common") over a smaller map of the biggest of
 * what lies in the last of them (`chain`, `children`, measured in the same
 * scan). A folder's box opens it (the same scan as the list's rows); a file's
 * only tells.
 */
import { motion } from "framer-motion";
import { ChevronRight } from "lucide-react";
import { type CSSProperties, Fragment, useEffect, useLayoutEffect, useRef, useState } from "react";
import { formatBytes } from "@/app/library";
import { loadTorrentSettings, useTorrents } from "@/app/torrents";
import { formatCount, useT } from "@/i18n";
import { formatPercent } from "@/lib/format";
import type { FolderEntry, FolderScan } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useSystem } from "./system-store";
import { type LabelSize, labelSize, type MapKind, mapEntries, mapKind, mapTone, nests, squarify } from "./treemap";

/** The kind's mark: the drive card's colours, as a dot only. */
const DOT: Record<MapKind, string> = { games: "bg-brand", downloads: "bg-work-download", other: "bg-muted-foreground/60" };
/** A neutral box: a little stronger with the share, so neighbours read apart, never a tint. */
const TONE = ["bg-foreground/[0.07]", "bg-foreground/[0.05]", "bg-foreground/[0.035]"] as const;

/** Room between boxes, px. */
const GAP = 3;
/** A box narrower or lower than this is not drawn: its padding alone would push it past the map's edge. */
const SMALLEST = 12;
/** A nested folder's header and the inner map's inset, px. */
const HEADER = 46;
const INSET = 6;

const BOX = "absolute flex overflow-hidden rounded-[6px] border border-hairline text-left";
const OPENABLE =
  "outline-none transition-colors duration-150 hover:border-hairline-strong hover:bg-foreground/[0.09] focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-default";

type Box = { entry: FolderEntry | null; bytes: number };

/** Boxes for `entries` and the rest of them as one, laid into `w` × `h`. */
function layout(entries: readonly FolderEntry[], w: number, h: number, max?: number, minShare?: number) {
  const { shown, rest } = mapEntries(entries, max, minShare);
  const items: { item: Box; value: number }[] = shown.map((entry) => ({ item: { entry, bytes: entry.bytes }, value: entry.bytes }));
  if (rest) items.push({ item: { entry: null, bytes: rest.bytes }, value: rest.bytes });
  return { tiles: squarify(items, w, h), rest, sum: items.reduce((s, i) => s + i.value, 0) };
}

/** Name, size and share, as big as the box allows. */
function Label({ name, bytes, share, size, open, kind, w }: { name: string; bytes: number; share: number; size: LabelSize; open: boolean; kind: MapKind; w: number }) {
  if (size === "none") return null;
  if (size === "small") {
    return <span className={cn("block w-full truncate text-[12px] leading-tight", open ? "text-foreground" : "text-muted-foreground")}>{name}</span>;
  }
  return (
    <span className="flex w-full min-w-0 flex-col gap-1">
      <span className="flex min-w-0 items-start gap-1.5">
        <span aria-hidden className={cn("size-2 shrink-0 rounded-[2px]", DOT[kind], size === "big" ? "mt-[6px]" : "mt-[5px]")} />
        <span className={cn("min-w-0 flex-1 truncate leading-tight", size === "big" ? "text-[15px]" : "text-[13px]", open ? "font-medium text-foreground" : "text-muted-foreground")}>
          {name}
        </span>
      </span>
      {size === "big" ? (
        <span className="flex items-baseline gap-2 pl-3.5">
          <span className="numeric text-[20px] leading-none text-foreground">{formatBytes(bytes)}</span>
          <span className="numeric text-[12px] text-muted-foreground">{formatPercent(share)}</span>
        </span>
      ) : (
        <span className="numeric block truncate pl-3.5 text-[12px] leading-tight text-muted-foreground">
          {formatBytes(bytes)}
          {/* Narrower, "· %5" would be cut off. */}
          {w >= 150 ? <span className="text-faint"> · {formatPercent(share)}</span> : null}
        </span>
      )}
    </span>
  );
}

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
  const kindOf = (entry: Pick<FolderEntry, "path" | "isDir">): MapKind => mapKind(entry, gameDirs, downloadDir);
  const top = layout(scan.entries, size.w, size.h);
  // Filled while the boxes are drawn, read by the legend below them.
  const kinds = new Set<MapKind>();
  const shareOf = (bytes: number) => (scan.totalBytes > 0 ? bytes / scan.totalBytes : 0);

  /** One box: a folder opens, a file or the rest only tells. */
  const leaf = (entry: FolderEntry | null, bytes: number, share: number, w: number, h: number, style: CSSProperties, name: string, key: string) => {
    const kind: MapKind = entry ? kindOf(entry) : "other";
    if (entry) kinds.add(kind);
    const open = entry?.isDir === true;
    const fits = labelSize(w, h);
    const look = cn(BOX, fits === "big" ? "p-3" : "p-2", TONE[mapTone(share)], !entry && "border-dashed bg-transparent");
    const body = <Label name={name} bytes={bytes} share={share} size={fits} open={open} kind={kind} w={w} />;
    const title = `${name} · ${formatBytes(bytes)} · ${formatPercent(share)}`;
    return open && entry ? (
      <button
        key={key}
        type="button"
        disabled={busy}
        title={title}
        aria-label={t.map.open(entry.name, formatBytes(bytes))}
        onClick={() => onOpen(entry.path)}
        style={style}
        className={cn(look, OPENABLE)}
      >
        {body}
      </button>
    ) : (
      <div key={key} title={title} style={style} className={look}>
        {body}
      </div>
    );
  };

  /** A big folder: its header (the chain, folded) over a map of the chain's end. */
  const nested = (entry: FolderEntry, share: number, w: number, h: number, style: CSSProperties) => {
    const parts = [entry.name, ...entry.chain];
    const end = [entry.path, ...entry.chain].join("\\");
    const kind = kindOf(entry);
    kinds.add(kind);
    const innerW = w - INSET * 2;
    const innerH = h - HEADER - INSET;
    const inner = layout(entry.children, innerW, innerH, 16, 0.006);
    return (
      <div key={entry.path} style={style} className="absolute overflow-hidden rounded-[7px] border border-hairline bg-foreground/[0.03]">
        <button
          type="button"
          disabled={busy}
          title={end}
          aria-label={t.map.open(parts.join(" › "), formatBytes(entry.bytes))}
          onClick={() => onOpen(end)}
          className="flex w-full items-center gap-2 px-3 text-left outline-none transition-colors duration-150 hover:bg-foreground/[0.05] focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset disabled:cursor-default"
          style={{ height: HEADER }}
        >
          <span aria-hidden className={cn("size-2 shrink-0 rounded-[2px]", DOT[kind])} />
          <span className="flex min-w-0 flex-1 items-center gap-1 truncate text-[15px]">
            {parts.map((part, i) => (
              <Fragment key={`${part}-${i}`}>
                {i > 0 ? <ChevronRight aria-hidden className="size-3.5 shrink-0 text-faint" /> : null}
                <span className={cn("truncate", i === parts.length - 1 ? "font-medium text-foreground" : "text-muted-foreground")}>{part}</span>
              </Fragment>
            ))}
          </span>
          <span className="numeric shrink-0 text-[20px] leading-none text-foreground">{formatBytes(entry.bytes)}</span>
          <span className="numeric shrink-0 text-[12px] text-muted-foreground">{formatPercent(share)}</span>
        </button>
        <div className="absolute" style={{ left: INSET, top: HEADER, width: innerW, height: innerH }}>
          {inner.tiles.map(({ item, x, y, w: cw, h: ch }) => {
            const iw = cw - GAP;
            const ih = ch - GAP;
            if (iw < SMALLEST || ih < SMALLEST) return null;
            // Inner shares are of the whole analysed folder, as the header's.
            const cShare = inner.sum > 0 ? (item.bytes / inner.sum) * share : 0;
            const name = item.entry ? item.entry.name : t.map.rest(formatCount(inner.rest?.count ?? 0));
            const key = item.entry ? `${item.entry.path}-${item.entry.isDir}` : `${entry.path}-rest`;
            return leaf(item.entry, item.bytes, cShare, iw, ih, { left: x + GAP / 2, top: y + GAP / 2, width: iw, height: ih }, name, key);
          })}
        </div>
      </div>
    );
  };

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
        {top.tiles.map(({ item, x, y, w: tw, h: th }) => {
          const w = tw - GAP;
          const h = th - GAP;
          if (w < SMALLEST || h < SMALLEST) return null;
          const { entry, bytes } = item;
          const share = shareOf(bytes);
          const style = { left: x + GAP / 2, top: y + GAP / 2, width: w, height: h };
          if (entry && nests(entry, share, w, h)) return nested(entry, share, w, h, style);
          const name = entry ? entry.name : t.map.rest(formatCount(top.rest?.count ?? 0));
          return leaf(entry, bytes, share, w, h, style, name, entry ? `${entry.path}-${entry.isDir}` : "rest");
        })}
      </motion.div>
      <ul className="mt-3 flex flex-wrap items-center gap-x-5 gap-y-1.5 text-[12px] text-muted-foreground">
        {(["games", "downloads", "other"] as const)
          .filter((k) => kinds.has(k))
          .map((k) => (
            <li key={k} className="flex items-center gap-1.5">
              <span aria-hidden className={cn("size-2 rounded-[2px]", DOT[k])} />
              {t.map[k]}
            </li>
          ))}
        <li className="ml-auto text-faint">{t.map.hint}</li>
      </ul>
    </div>
  );
}
