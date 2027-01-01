/**
 * What the films' page shows and in which order. Pure: also run by `pnpm test`.
 * - `pick`: search, kind, time and order over the list; `counts`: the kinds there are.
 * - `goingOn`: what was begun, for the row on top; `endsAt`: when it would be over.
 * - `cardLine`: the line under a poster; `watchLabel`: the filled button of a title's page.
 * - `season…`, `strip`: how a season stands, in numbers and as one stroke.
 */
import { collator, dateFormat, type Messages } from "../../i18n/index.ts";
import { fold } from "../../lib/fold.ts";
import { formatEta } from "../../lib/format.ts";
import type { Season, TitleCard, TitleEpisode, TitlePage, Version, Watchable } from "../../lib/tauri.ts";

export const KINDS = ["all", "film", "series", "anime", "asks"] as const;
export type KindFilter = (typeof KINDS)[number];
export const SORTS = ["recent", "added", "name", "length"] as const;
export type MediaSort = (typeof SORTS)[number];
/** Minutes; `0`: any length. */
export const TIMES = [0, 30, 60, 90, 120, 180] as const;
export type TimeLimit = (typeof TIMES)[number];

export interface Filter {
  query: string;
  kind: KindFilter;
  time: TimeLimit;
  sort: MediaSort;
  /** Without what was seen to the end. */
  unseen: boolean;
}

const ofKind = (title: TitleCard, kind: KindFilter): boolean =>
  kind === "all" || (kind === "asks" ? title.ask !== null : kind === "anime" ? title.anime : !title.anime && title.kind === kind);

/** The kinds worth a choice: none while everything is of one kind. */
export function counts(titles: readonly TitleCard[]): { kind: KindFilter; count: number }[] {
  const found = KINDS.map((kind) => ({ kind, count: titles.filter((t) => ofKind(t, kind)).length })).filter((k) => k.count > 0);
  return found.some((k) => k.kind !== "all" && k.count < titles.length) ? found : [];
}

/** Seen to the end, and not begun again. */
export const isSeen = (title: Pick<TitleCard, "watched" | "goesOn">): boolean => title.watched && !title.goesOn;

/** When something was last done with it. */
const touched = (title: TitleCard): number => Math.max(title.seenAt ?? 0, title.addedAt);

/** With a time picked: what fits and was not seen comes first, then what was; what has no known length stays, last. */
export function pick(titles: readonly TitleCard[], { query, kind, time, sort, unseen }: Filter): TitleCard[] {
  const needle = fold(query.trim());
  const secs = time * 60;
  const found = titles.filter(
    (t) => ofKind(t, kind) && !(unseen && isSeen(t)) && (needle === "" || [t.name, ...t.names].some((name) => fold(name).includes(needle))) && (secs === 0 || (t.upNext !== null && (t.left === null || t.left <= secs))),
  );
  const names = collator({ numeric: true, sensitivity: "base" });
  const byName = (a: TitleCard, b: TitleCard) => names.compare(a.name, b.name);
  const byLength = (a: TitleCard, b: TitleCard) => (a.left ?? Infinity) - (b.left ?? Infinity) || byName(a, b);
  const order: Record<MediaSort, (a: TitleCard, b: TitleCard) => number> = {
    recent: (a, b) => touched(b) - touched(a) || byName(a, b),
    added: (a, b) => b.addedAt - a.addedAt || byName(a, b),
    name: byName,
    // `Infinity - Infinity` is not a number, and not an order.
    length: (a, b) => (a.left === null && b.left === null ? byName(a, b) : byLength(a, b)),
  };
  const place = (t: TitleCard) => (secs === 0 ? 0 : t.left === null ? 2 : isSeen(t) ? 1 : 0);
  return found.sort((a, b) => place(a) - place(b) || order[sort](a, b));
}

/** Titles that only wait for their drive. */
export const waitsForDrive = (titles: readonly TitleCard[]): number => titles.filter((t) => t.upNext === null && t.state === "away").length;

/** Begun and not finished, and a series whose next episode is here: the last one first. */
export const goingOn = (titles: readonly TitleCard[], most = 3): TitleCard[] =>
  titles
    .filter((t) => t.upNext !== null && (t.goesOn || (t.kind === "series" && t.seenAt !== null && !t.watched && t.state === "ready")))
    .sort((a, b) => (b.seenAt ?? 0) - (a.seenAt ?? 0))
    .slice(0, most);

/** 0–1 of what "watch" opens. */
export const shareOf = ({ seconds, left }: Pick<TitleCard, "seconds" | "left">): number => (seconds === null || left === null || seconds <= 0 ? 0 : Math.min(1, Math.max(0, 1 - left / seconds)));

/** `22:47`. `now`: unix milliseconds. */
export const endsAt = (now: number, secs: number): string => dateFormat({ hour: "numeric", minute: "2-digit" }).format(new Date(now + secs * 1000));

/** `S1 B3`, `B28`; `null`: a film, or an episode nobody could place. */
export function markOf(watchable: Pick<Watchable, "season" | "episode" | "absolute"> | null, m: Messages): string | null {
  if (watchable === null) return null;
  if (watchable.episode !== null) return m.media.mark(watchable.season, watchable.episode, null);
  return watchable.absolute === null ? null : m.media.mark(null, watchable.absolute, null);
}

/** Under the name on a card: the question first, then what can be watched. `now` only while a time is picked. */
export function cardLine(title: TitleCard, now: number | null, m: Messages): string {
  const c = m.media.card;
  if (title.ask !== null) return c.ask[title.ask];
  const mark = markOf(title.upNext, m);
  const parts: string[] = [];
  if (title.upNext === null) return m.media.version.state[title.state];
  if (now !== null) {
    if (mark !== null) parts.push(mark);
    else if (title.left !== null) parts.push(formatEta(title.left));
    parts.push(title.left === null ? m.media.time.unknown : m.media.ends(endsAt(now, title.left)));
    return parts.join(" · ");
  }
  if (title.goesOn) return [...(mark === null ? [] : [mark]), ...(title.left === null ? [] : [m.media.left(formatEta(title.left))])].join(" · ") || m.media.goOn.title;
  if (title.watched) return [c.watched, ...(title.year === null ? [] : [String(title.year)])].join(" · ");
  if (title.state === "arriving") return [m.media.version.state.arriving, ...(mark === null ? [] : [mark])].join(" · ");
  if (mark !== null) return c.next(mark);
  return [...(title.year === null ? [] : [String(title.year)]), ...(title.seconds === null ? [] : [formatEta(title.seconds)])].join(" · ") || m.media.page.kind[title.kind];
}

export function watchLabel(card: TitleCard, m: Messages): string {
  const p = m.media.page;
  if (card.upNext === null) return m.media.version.state[card.state];
  const { season, episode, absolute } = card.upNext;
  const mark = markOf(card.upNext, m);
  if (mark === null) return card.goesOn ? p.goOn : card.watched ? p.again : p.watch;
  return card.goesOn ? p.goOnEpisode(mark) : card.watched ? p.againEpisode(mark) : p.watchEpisode(episode === null ? null : season, episode ?? absolute ?? 0);
}

/** Under the filled button, what there is to know first: why it opens nothing, that all was seen, or what is skipped. */
export function standLine(page: TitlePage, m: Messages): string | null {
  const { card } = page;
  const p = m.media.page;
  if (card.upNext === null) return card.state === "away" ? p.away : null;
  if (card.kind === "series" && isSeen(card)) return p.allSeen;
  const gap = skipped(page);
  return gap === null ? null : p.skipped(m.media.mark(null, gap.from, gap.to > gap.from ? gap.to : null), gap.to > gap.from);
}

/** The first episodes between the last one seen and the one that is next which cannot be opened now. Within a season: nobody knows here how long one is. */
function skipped({ card, seasons }: TitlePage): { from: number; to: number } | null {
  const fileId = card.upNext?.fileId;
  const numberOf = (e: TitleEpisode) => e.number ?? e.absolute ?? 0;
  for (const { number, episodes } of seasons) {
    const at = episodes.findIndex((e) => e.versions.some((v) => v.fileId === fileId));
    const next = episodes[at];
    if (next === undefined || number === 0) continue;
    const last = episodes.slice(0, at).findLast(isWatched);
    if (last === undefined) return null;
    const opens = (n: number) => episodes.some((e) => numberOf(e) <= n && n <= (e.numberTo ?? numberOf(e)) && e.versions.some((v) => v.state === "ready" || v.state === "arriving"));
    const end = numberOf(next);
    let from = (last.numberTo ?? numberOf(last)) + 1;
    while (from < end && opens(from)) from++;
    if (from >= end) return null;
    let to = from;
    while (to + 1 < end && !opens(to + 1)) to++;
    return { from, to };
  }
  return null;
}

// ── Files ─────────────────────────────────────────────────────────────────

/** `2160p HDR10`. */
export const qualityOf = ({ resolution, hdr }: Pick<Version, "resolution" | "hdr">): string | null => [resolution, hdr].filter((x) => x !== null).join(" ") || null;

/** Why "watch" opens this file: only when there is another it could open. */
export function whyLine(page: TitlePage, m: Messages): string | null {
  const { card, why } = page;
  if (why === null || card.upNext === null) return null;
  const versions = versionsOf(page, card.upNext.fileId);
  const version = versions.find((v) => v.fileId === card.upNext?.fileId);
  if (version === undefined || versions.length < 2) return null;
  return m.media.page.why[why](qualityOf(version) ?? version.fileName);
}

/** All files of what `fileId` belongs to: the film, or its episode. */
export const versionsOf = (page: TitlePage, fileId: string): Version[] =>
  [page.versions, ...page.seasons.flatMap((s) => s.episodes.map((e) => e.versions))].find((versions) => versions.some((v) => v.fileId === fileId)) ?? [];

/** Language names as the interface writes them, in the file's order, each once. */
export function languagesOf(codes: readonly { code: string }[], tag: string): string {
  const names = new Intl.DisplayNames([tag], { type: "language" });
  const named = codes.map(({ code }) => {
    try {
      const name = names.of(code) ?? code;
      return name.charAt(0).toLocaleUpperCase(tag) + name.slice(1);
    } catch {
      return code;
    }
  });
  return [...new Set(named)].join(", ");
}

// ── Episodes ──────────────────────────────────────────────────────────────

/** The version an episode's row speaks of: the one the page's own button opens, else one begun, else one that can be watched, else the first. */
export const mainVersion = (episode: TitleEpisode, next: string | null = null): Version | null =>
  episode.versions.find((v) => v.fileId === next) ?? episode.versions.find((v) => v.position !== null && (v.state === "ready" || v.state === "arriving")) ?? episode.versions.find((v) => v.state === "ready") ?? episode.versions.find((v) => v.state === "arriving") ?? episode.versions[0] ?? null;

export const isHere = (episode: TitleEpisode): boolean => episode.versions.some((v) => v.state === "ready");
/** Seen, and in none of its files begun again. */
export const isWatched = (episode: Pick<TitleEpisode, "versions">): boolean => episode.versions.some((v) => v.watched) && episode.versions.every((v) => v.position === null);

/** Every file that "seen" speaks of: without the extras, and without the specials unless there is nothing else. */
function regularOf({ versions, seasons, unplaced }: TitlePage): Version[] {
  const of = (some: readonly Season[]) => some.flatMap((s) => s.episodes.flatMap((e) => e.versions));
  const regular = [...versions, ...of(seasons.filter((s) => s.number !== 0)), ...unplaced];
  return regular.length > 0 ? regular : of(seasons);
}
export const filesOf = (page: TitlePage): string[] => regularOf(page).map((v) => v.fileId);
/** There is something to take back. */
export const anySeen = (page: TitlePage): boolean => regularOf(page).some((v) => v.watched);

/** The files of everything up to an episode, itself too. Nobody knows which season a counted episode is of: those go by themselves. */
export function filesUpTo({ seasons }: TitlePage, season: Season, index: number): string[] {
  const before = season.number === null ? [] : seasons.filter((s) => s.number !== null && s.number > 0 && s.number < (season.number ?? 0)).flatMap((s) => s.episodes);
  return [...before, ...season.episodes.slice(0, index + 1)].flatMap((e) => e.versions.map((v) => v.fileId));
}

/** That many of `folded` episodes still are: somebody may have said since that they were not seen. */
export const stillFolded = ({ episodes }: Season, folded: number): number => (episodes.slice(0, folded).every(isWatched) ? folded : 0);

/** More seen episodes in a row than this, right before the next one, become one line. */
const MOST_SEEN = 5;

/** How many episodes at the top are folded into one line: all that were seen before the next one but the last of them. */
export function foldedOf({ episodes }: Season, next: string | null): number {
  const at = next === null ? -1 : episodes.findIndex((e) => e.versions.some((v) => v.fileId === next));
  return at > MOST_SEEN && episodes.slice(0, at).every(isWatched) ? at - 1 : 0;
}

/** Its day, as `YYYY-MM-DD` of this PC, has not come. */
export const isAhead = (episode: Pick<TitleEpisode, "airDay" | "airAt">, now: number): boolean => {
  if (episode.airAt !== null) return episode.airAt * 1000 > now;
  return episode.airDay !== null && episode.airDay > dayOf(now);
};

export function dayOf(now: number): string {
  const d = new Date(now);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/** `10 Ocak Pazar`; with the hour only when the guide knows it, and with the year only when it is another one. */
export function airText({ airDay, airAt }: Pick<TitleEpisode, "airDay" | "airAt">, now: number): string | null {
  if (airAt === null && airDay === null) return null;
  const [y, mo, d] = (airDay ?? "").split("-").map(Number);
  const at = airAt === null ? new Date(y ?? 0, (mo ?? 1) - 1, d ?? 1) : new Date(airAt * 1000);
  const other = at.getFullYear() !== new Date(now).getFullYear();
  return dateFormat({ day: "numeric", month: other || airAt !== null ? "short" : "long", ...(other ? { year: "numeric" } : { weekday: "short" }), ...(airAt === null ? {} : { hour: "2-digit", minute: "2-digit" }) }).format(at);
}

export function episodeName(episode: TitleEpisode, m: Messages): string {
  const e = m.media.episode;
  if (episode.name !== null) return episode.name;
  const n = episode.number ?? episode.absolute;
  if (n === null) return mainVersion(episode)?.fileName ?? "";
  return episode.numberTo === null ? e.nameless(n) : e.span(n, episode.numberTo);
}

export type Ink = "watched" | "here" | "away" | "ahead";
export interface Stretch {
  key: string;
  number: string;
  /** Its share of the season's length. */
  length: number;
  ink: Ink;
  /** 0–1 that was watched, when it was begun. */
  begun: number;
}

/** Above this many episodes the gaps between them would eat the stroke. */
const MOST_STRETCHES = 26;

/** Neighbours of one ink as one stretch, once there are too many to tell apart. */
export function joined(stretches: readonly Stretch[]): { stretches: Stretch[]; many: boolean } {
  if (stretches.length <= MOST_STRETCHES) return { stretches: [...stretches], many: false };
  const found: Stretch[] = [];
  for (const one of stretches) {
    const last = found.at(-1);
    if (last !== undefined && last.ink === one.ink && last.begun === 0 && one.begun === 0) last.length += one.length;
    else found.push({ ...one });
  }
  return { stretches: found, many: true };
}

/** A season as one stroke: every episode as long as it runs. Where nobody knows, as long as the others on average. */
export function strip({ episodes }: Season, now: number): Stretch[] {
  const lengths = episodes.map((e) => e.versions.find((v) => v.duration !== null)?.duration ?? e.runtime);
  const known = lengths.filter((l): l is number => l !== null && l > 0);
  const usual = known.length > 0 ? known.reduce((a, b) => a + b, 0) / known.length : 1;
  return episodes.map((e, i) => {
    const version = mainVersion(e);
    const length = lengths[i] ?? 0;
    return {
      key: `${e.season}:${e.number}:${e.absolute}:${i}`,
      number: `${e.number ?? e.absolute ?? "?"}${e.numberTo === null ? "" : `–${e.numberTo}`}`,
      length: length > 0 ? length : usual,
      ink: isWatched(e) ? "watched" : isHere(e) ? "here" : isAhead(e, now) ? "ahead" : "away",
      begun: !isWatched(e) && version?.position != null && version.duration !== null && version.duration > 0 ? Math.min(1, version.position / version.duration) : 0,
    };
  });
}

/** `2 izlendi · 4 burada · 8 bölüm`. */
export function seasonLine({ episodes }: Season, m: Messages): string {
  const s = m.media.season;
  const [watched, here] = [episodes.filter(isWatched).length, episodes.filter(isHere).length];
  return [...(watched > 0 ? [s.watched(watched)] : []), ...(here < episodes.length ? [s.here(here)] : []), s.all(episodes.length)].join(" · ");
}

/** The season of what is next, else the last one with a file. */
export function firstSeason({ seasons, card }: TitlePage): number {
  const holds = (fileId: string) => seasons.findIndex((s) => s.episodes.some((e) => e.versions.some((v) => v.fileId === fileId)));
  const next = card.upNext === null ? -1 : holds(card.upNext.fileId);
  return next >= 0 ? next : Math.max(0, seasons.findLastIndex((s) => s.episodes.some((e) => e.versions.length > 0)));
}

export const seasonTitle = ({ number }: Pick<Season, "number">, m: Messages): string => (number === null ? m.media.season.counted : number === 0 ? m.media.season.specials : m.media.season.title(number));

// ── Typed by the user ─────────────────────────────────────────────────────

/** `null`: nothing was written; `undefined`: it is not a year. */
export function readYear(text: string): number | null | undefined {
  const written = text.trim();
  if (written === "") return null;
  return /^\d{4}$/.test(written) && Number(written) >= 1880 && Number(written) <= 2100 ? Number(written) : undefined;
}

/** A season or an episode: `0` are the specials. */
export function readCount(text: string): number | null | undefined {
  const written = text.trim();
  if (written === "") return null;
  return /^\d{1,4}$/.test(written) ? Number(written) : undefined;
}
