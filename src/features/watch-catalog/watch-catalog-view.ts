/**
 * What the watch catalog's page shows and in which order. Pure: also run by `pnpm test`.
 * - `pick`: search, the filters of "Süz" and the order; `narrowed`, `filtersOn`: what of it leaves something out.
 * - `genresOf`, `decadesOf`, `sortsOf`, `kindsOf`: what can be chosen, read from what is listed.
 * - `shelvesOf`: a row for each tab that holds something, for Hepsi in the grid.
 * - `rowsOf`: the list, with a heading for each day when it is ordered by date.
 * - `cardLine`, `listLine`, `aboutLine`: the line under a poster, beside a name in the list, and under the name on its page.
 * - `readShare`: how far its source is read, never 100 % before it is stored.
 */
import type { WatchEntry, WatchSeason, WatchStep } from "../../lib/tauri.ts";
import { collator, type Messages } from "../../i18n/index.ts";
import { fold } from "../../lib/fold.ts";
import { formatEta } from "../../lib/format.ts";
import { type MediaTab, ofTab, TABS } from "../../lib/media-tabs.ts";

export const SORTS = ["added", "name", "episodes", "year"] as const;
export type WatchSort = (typeof SORTS)[number];

export const VIEWS = ["list", "grid"] as const;
export type WatchView = (typeof VIEWS)[number];

/** `null`, `false`: any. */
export interface Narrow {
  genre: string | null;
  /** Its first year: `2020`. */
  decade: number | null;
  /** Only what came since the page was last opened. */
  fresh: boolean;
  /** Only what has a download for a whole season. */
  batch: boolean;
}
export const ANY: Narrow = { genre: null, decade: null, fresh: false, batch: false };

const decadeOf = (year: number): number => Math.floor(year / 10) * 10;

/** How many filters of "Süz" are on: the number on its button. */
export const filtersOn = ({ genre, decade, fresh, batch }: Narrow): number => [genre !== null, decade !== null, fresh, batch].filter(Boolean).length;

export const narrowed = (query: string, narrow: Narrow): boolean => query.trim() !== "" || filtersOn(narrow) > 0;

/** `since`: when the page was opened before; `null` the first time, when nothing is new. */
export const isFresh = (entry: Pick<WatchEntry, "addedAt">, since: number | null): boolean => since !== null && entry.addedAt > since;

export function pick(entries: readonly WatchEntry[], query: string, { genre, decade, fresh, batch }: Narrow, sort: WatchSort, since: number | null = null): WatchEntry[] {
  const needle = fold(query.trim());
  const names = collator({ numeric: true, sensitivity: "base" });
  const byName = (a: WatchEntry, b: WatchEntry) => names.compare(a.name, b.name);
  const order: Record<WatchSort, (a: WatchEntry, b: WatchEntry) => number> = {
    added: (a, b) => b.addedAt - a.addedAt || byName(a, b),
    name: byName,
    episodes: (a, b) => b.episodes - a.episodes || byName(a, b),
    // Without a year: last, not gone.
    year: (a, b) => (b.year ?? 0) - (a.year ?? 0) || byName(a, b),
  };
  return entries
    .filter(
      (e) =>
        (needle === "" || [e.name, e.originalName ?? ""].some((name) => fold(name).includes(needle))) &&
        (genre === null || e.genres.includes(genre)) &&
        (decade === null || (e.year !== null && decadeOf(e.year) === decade)) &&
        (!fresh || isFresh(e, since)) &&
        (!batch || e.batch),
    )
    .sort(order[sort]);
}

export const genresOf = (entries: readonly WatchEntry[]): string[] => [...new Set(entries.flatMap((e) => e.genres))].sort(collator({ sensitivity: "base" }).compare);

/** The latest first. */
export const decadesOf = (entries: readonly WatchEntry[]): number[] => [...new Set(entries.flatMap((e) => (e.year === null ? [] : [decadeOf(e.year)])))].sort((a, b) => b - a);

/** An order that would only shuffle nothing is not offered: by year while no year is known, by episodes while there are only films. */
export const sortsOf = (entries: readonly WatchEntry[]): WatchSort[] =>
  SORTS.filter((s) => (s === "year" ? entries.some((e) => e.year !== null) : s === "episodes" ? entries.some((e) => e.episodes > 0) : true));

/** An order that is not offered any more is the first one. */
export const sortOr = (sort: WatchSort, offered: readonly WatchSort[]): WatchSort => (offered.includes(sort) ? sort : "added");

/** A choice that nothing listed answers any more is none. */
export const stillThere = (narrow: Narrow, genres: readonly string[], decades: readonly number[]): Narrow => ({
  ...narrow,
  genre: narrow.genre !== null && genres.includes(narrow.genre) ? narrow.genre : null,
  decade: narrow.decade !== null && decades.includes(narrow.decade) ? narrow.decade : null,
});

export type ShelfTab = Exclude<MediaTab, "all">;

/** The kinds the catalog holds. With one alone there are no tabs: a strip of one would be a label. */
export const kindsOf = (entries: readonly WatchEntry[]): ShelfTab[] => TABS.filter((tab): tab is ShelfTab => tab !== "all" && ofTab(entries, tab).length > 0);

export const shelvesOf = (entries: readonly WatchEntry[], sort: WatchSort): { tab: ShelfTab; entries: WatchEntry[] }[] =>
  kindsOf(entries).map((tab) => ({ tab, entries: pick(ofTab(entries, tab), "", ANY, sort) }));

/** One line of the list: a heading (a day of the last week, or an earlier month), or an entry. */
export type ListRow = { day: number; month: boolean } | { entry: WatchEntry };

/** Local midnight of a moment, in milliseconds. */
export const dayOf = (unix: number): number => new Date(unix * 1000).setHours(0, 0, 0, 0);

/** The first day of its month, local, in milliseconds. */
const monthOf = (unix: number): number => {
  const date = new Date(unix * 1000);
  return new Date(date.getFullYear(), date.getMonth(), 1).getTime();
};

/**
 * Ordered by date, the list has headings: one for each day of the last week, where releases come
 * daily, and one for each month before it, where a heading per day would stand over a single row.
 * In any other order the list is only the entries. `now`: milliseconds.
 */
export function rowsOf(entries: readonly WatchEntry[], sort: WatchSort, now: number): ListRow[] {
  if (sort !== "added") return entries.map((entry) => ({ entry }));
  const weekAgo = new Date(now).setHours(0, 0, 0, 0) - 6 * 86_400_000;
  const rows: ListRow[] = [];
  let last: number | null = null;
  for (const entry of entries) {
    const day = dayOf(entry.addedAt);
    const month = day < weekAgo;
    const its = month ? monthOf(entry.addedAt) : day;
    if (its !== last) rows.push({ day: (last = its), month });
    rows.push({ entry });
  }
  return rows;
}

/** `today`, `yesterday`, or how far back: the heading picks its words from this. `day`, `now`: milliseconds. */
export function dayAge(day: number, now: number): "today" | "yesterday" | "week" | "older" {
  const today = new Date(now).setHours(0, 0, 0, 0);
  const days = Math.round((today - day) / 86_400_000);
  return days <= 0 ? "today" : days === 1 ? "yesterday" : days < 7 ? "week" : "older";
}

const kindOf = ({ kind, anime }: WatchEntry, m: Messages): string => {
  const k = m.media.page.kind;
  return anime ? (kind === "film" ? k.animeFilm : k.anime) : k[kind];
};

/** `2026 · Dram`; what it is when neither is known. */
export const cardLine = (entry: WatchEntry, m: Messages): string =>
  [entry.year, entry.genres[0]].filter((x) => x != null).join(" · ") || (entry.episodes > 0 ? m.media.page.episodes(entry.episodes) : kindOf(entry, m));

/**
 * Beside a name in the list: how many episodes, and whether a whole season comes in one download.
 * The kind is said only where the catalog holds more than one.
 */
export function listLine(entry: WatchEntry, m: Messages, manyKinds: boolean): string {
  const w = m.watchCatalog;
  const length = entry.kind === "film" ? (entry.seconds === null ? null : formatEta(entry.seconds)) : entry.episodes > 0 ? m.media.page.episodes(entry.episodes) : null;
  return [manyKinds ? kindOf(entry, m) : null, entry.year, length, entry.batch ? w.batch : null].filter((x) => x !== null).join(" · ");
}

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

/** The season's one download holds every episode it lists. */
export const batchCoversAll = (season: WatchSeason): boolean =>
  season.batchSpan !== null && season.episodes.every((e) => e.number >= (season.batchSpan?.first ?? 0) && e.number <= (season.batchSpan?.last ?? 0));

/**
 * What the page's own button downloads: the season's one download, when there is one season and
 * it holds all of it. Anything else is chosen in the season's list.
 */
export const heroSeason = (seasons: readonly WatchSeason[]): WatchSeason | null => {
  const real = seasons.filter((s) => s.number > 0);
  const only = real.length === 1 ? real[0] : undefined;
  return only !== undefined && only.hasDownload && batchCoversAll(only) ? only : null;
};

/**
 * How far a reading is (0–1); `null` = nobody knows. It never says 100 % before the list is stored:
 * reading reaches 97, the last checks after it 98, storing 99.
 */
export function readShare(step: WatchStep | null): number | null {
  if (step === null) return null;
  if (step.phase === "storing") return 0.99;
  if (step.phase !== "reading" || step.total === null || step.total <= 0) return null;
  return step.read >= step.total ? 0.98 : Math.min(0.97, (step.read / step.total) * 0.97);
}

/** What the page showed last: the share, the most that was read, and whether this reading began again. */
export interface Shown {
  share: number | null;
  read: number;
  restarted: boolean;
}

/**
 * The share shown: it does not go back while the same reading goes on. When fewer were read than
 * before, the program began again: the share may then start lower, and the page says why for the
 * rest of that reading instead of jumping back in silence. Calling it twice with one step changes nothing.
 */
export function steadyShare(was: Shown | null, step: WatchStep | null): Shown {
  const share = readShare(step);
  if (step === null) return { share: null, read: 0, restarted: false };
  const reading = step.phase === "reading";
  const read = reading ? step.read : (was?.read ?? 0);
  if (was !== null && reading && step.read < was.read) return { share, read, restarted: true };
  const restarted = reading && was !== null && was.restarted;
  if (was === null || share === null || was.share === null) return { share, read: Math.max(read, was?.read ?? 0), restarted };
  return { share: Math.max(was.share, share), read: Math.max(read, was.read), restarted };
}
