/**
 * What the watch catalog's page shows and in which order. Pure: also run by `pnpm test`.
 * - `pick`: search, genre, decade and order; `narrowed`: whether any of them leaves something out.
 * - `genresOf`, `decadesOf`: what can be chosen, read from what is listed.
 * - `shelvesOf`: a row for each tab that holds something, for Hepsi.
 * - `cardLine`, `aboutLine`: the line under a poster, and the one under the name on its page.
 * - `readShare`: how far its source is read.
 */
import type { WatchEntry, WatchSeason, WatchStep } from "../../lib/tauri.ts";
import { collator, type Messages } from "../../i18n/index.ts";
import { fold } from "../../lib/fold.ts";
import { formatEta } from "../../lib/format.ts";
import { type MediaTab, ofTab, TABS } from "../../lib/media-tabs.ts";

export const SORTS = ["added", "year", "name"] as const;
export type WatchSort = (typeof SORTS)[number];

/** `null`: any. */
export interface Narrow {
  genre: string | null;
  /** Its first year: `2020`. */
  decade: number | null;
}
export const ANY: Narrow = { genre: null, decade: null };

const decadeOf = (year: number): number => Math.floor(year / 10) * 10;

export const narrowed = (query: string, { genre, decade }: Narrow): boolean => query.trim() !== "" || genre !== null || decade !== null;

export function pick(entries: readonly WatchEntry[], query: string, { genre, decade }: Narrow, sort: WatchSort): WatchEntry[] {
  const needle = fold(query.trim());
  const names = collator({ numeric: true, sensitivity: "base" });
  const byName = (a: WatchEntry, b: WatchEntry) => names.compare(a.name, b.name);
  const order: Record<WatchSort, (a: WatchEntry, b: WatchEntry) => number> = {
    added: (a, b) => b.addedAt - a.addedAt || byName(a, b),
    // Without a year: last, not gone.
    year: (a, b) => (b.year ?? 0) - (a.year ?? 0) || byName(a, b),
    name: byName,
  };
  return entries
    .filter(
      (e) =>
        (needle === "" || [e.name, e.originalName ?? ""].some((name) => fold(name).includes(needle))) &&
        (genre === null || e.genres.includes(genre)) &&
        (decade === null || (e.year !== null && decadeOf(e.year) === decade)),
    )
    .sort(order[sort]);
}

export const genresOf = (entries: readonly WatchEntry[]): string[] => [...new Set(entries.flatMap((e) => e.genres))].sort(collator({ sensitivity: "base" }).compare);

/** The latest first. */
export const decadesOf = (entries: readonly WatchEntry[]): number[] => [...new Set(entries.flatMap((e) => (e.year === null ? [] : [decadeOf(e.year)])))].sort((a, b) => b - a);

/** A choice that nothing listed answers any more is none. */
export const stillThere = ({ genre, decade }: Narrow, genres: readonly string[], decades: readonly number[]): Narrow => ({
  genre: genre !== null && genres.includes(genre) ? genre : null,
  decade: decade !== null && decades.includes(decade) ? decade : null,
});

export type ShelfTab = Exclude<MediaTab, "all">;
export const shelvesOf = (entries: readonly WatchEntry[], sort: WatchSort): { tab: ShelfTab; entries: WatchEntry[] }[] =>
  TABS.filter((tab) => tab !== "all")
    .map((tab) => ({ tab, entries: pick(ofTab(entries, tab), "", ANY, sort) }))
    .filter((shelf) => shelf.entries.length > 0);

const kindOf = ({ kind, anime }: WatchEntry, m: Messages): string => {
  const k = m.media.page.kind;
  return anime ? (kind === "film" ? k.animeFilm : k.anime) : k[kind];
};

/** `2026 · Dram`; what it is when neither is known. */
export const cardLine = (entry: WatchEntry, m: Messages): string => [entry.year, entry.genres[0]].filter((x) => x != null).join(" · ") || kindOf(entry, m);

/** `2026 · Dizi · 2 sezon`. The specials are not a season. */
export function aboutLine(entry: WatchEntry, all: readonly WatchSeason[], m: Messages): string {
  const p = m.media.page;
  const seasons = all.filter((s) => s.number > 0);
  const length = seasons.length > 1 ? p.seasons(seasons.length) : seasons[0] !== undefined ? p.episodes(seasons[0].episodes.length) : entry.seconds === null ? null : formatEta(entry.seconds);
  return [entry.year, kindOf(entry, m), length].filter((x) => x !== null).join(" · ");
}

export const seasonTitle = ({ number }: WatchSeason, m: Messages): string => (number === 0 ? m.media.season.specials : m.media.season.title(number));

/** The season a page opens with: the first one that is not the specials. */
export const firstSeason = (seasons: readonly WatchSeason[]): number => Math.max(0, seasons.findIndex((s) => s.number > 0));

/** How far a reading is (0–1); `null` = nobody knows. Storing comes after everything was read. */
export function readShare(step: WatchStep | null): number | null {
  if (step?.phase === "storing") return 1;
  return step?.phase !== "reading" || step.total === null || step.total <= 0 ? null : Math.min(1, step.read / step.total);
}
