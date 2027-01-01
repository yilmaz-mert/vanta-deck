/**
 * What the player's parts of the page say. Pure: also run by `pnpm test`.
 * - `cardFoot`: a finished film's line and its button; `runningFoot`: the same for a download that still runs.
 * - `comingSaid`: what a video that arrives says, `callable`: whether one can wait for it.
 * - `setupShare`: how far the one-time download is.
 * - `languageOptions`, `picked`, `withFirst`, `withSecond`: the two language
 *   choices in Settings.
 */
import type { Messages } from "../../i18n/index.ts";
import { formatClock, formatEta } from "../../lib/format.ts";
import type { Coming, Episode, Episodes, PlayerState, PlayerStep } from "../../lib/tauri.ts";

/** `asList`: there is more than one video to pick from. `warning`: there is nothing to open. */
export interface CardFoot {
  text: string;
  warning: boolean;
  goesOn: boolean;
  asList: boolean;
  /** They are episodes, not versions of a film. */
  series: boolean;
}

const EPISODE = /\bS\d+E\d+.*$/i;
/** `S01E02` of `Show S01E02`: on the card of the show the rest is said. */
const short = (title: string): string => EPISODE.exec(title)?.[0] ?? title;

export function cardFoot({ episodes, upNext }: Episodes, m: Messages): CardFoot {
  const c = m.player.card;
  const own = episodes.filter((e) => !e.extra);
  const next = episodes.find((e) => e.id === upNext) ?? null;
  const open = episodes.some((e) => e.playing);
  const there = own.filter((e) => e.state === "ready").length;
  const series = own.every((e) => EPISODE.test(e.title));
  const text = () => {
    if (open) return c.open;
    if (next === null) return c.gone;
    const several = own.length > 1;
    if (next.position !== null) return c.leftAt(several ? `${short(next.title)}, ${formatClock(next.position)}` : formatClock(next.position));
    // Rust names one that was watched only when nothing else is left.
    if (next.watched) return several && there > 1 ? c.allWatched(there) : c.watched;
    if (!several || there <= 1) return c.ready;
    return own.some((e) => e.watched) ? c.next(short(next.title)) : c.count(there, series);
  };
  return { text: text(), warning: next === null && !open, goesOn: goesOn(next), asList: episodes.length > 1, series };
}

/** In a column of the list, and as a sentence. What stops the download comes before how long it takes. */
export function comingSaid({ flow, fetch }: Coming, preparing: boolean, m: Messages): { short: string; text: string } {
  const c = m.player.coming;
  if (preparing) return c.preparing;
  if (flow.kind === "now") return c.now;
  if (fetch !== "arriving") return c[fetch];
  if (flow.kind !== "in") return c[flow.kind];
  const time = formatEta(flow.seconds);
  return { short: c.wait.short(time), text: c.wait.text(time) };
}

/** It can be waited for; a wish that was made can always be taken back. */
export const callable = ({ coming }: Pick<Episode, "coming">): boolean => coming !== null && (coming.called || (coming.flow.kind !== "now" && coming.fetch !== "failed"));

/** One that arrives can be opened at any time; only a download that failed brings nothing more. */
export const canOpen = ({ state, coming }: Pick<Episode, "state" | "coming">): boolean => state === "ready" || (state === "arriving" && coming?.fetch !== "failed");

/** The video the button of a running download opens, and what is said of it; `null`: there is none. */
export function runningFoot({ episodes, upNext }: Episodes, preparing: string | null, m: Messages): { episode: Episode; text: string } | null {
  const c = m.player.card;
  const own = episodes.filter((e) => !e.extra);
  const episode =
    episodes.find((e) => e.playing) ??
    episodes.find((e) => e.id === preparing) ??
    // Rust names one that was watched, or an extra, only when no other can begin yet; here the next one that comes is told.
    episodes.find((e) => e.id === upNext && !((e.watched || e.extra) && e.position === null)) ??
    own.find((e) => e.state === "arriving" && !e.watched) ??
    episodes.find((e) => e.id === upNext) ??
    // Nothing of any is there: the first one that comes.
    own.find((e) => e.state === "arriving") ??
    own[0] ??
    episodes[0];
  if (episode === undefined) return null;
  const said = () => {
    if (episode.playing) return c.open;
    if (episode.coming !== null) return comingSaid(episode.coming, episode.id === preparing, m).text;
    if (episode.state === "checking") return m.player.coming.checking.text;
    if (episode.state === "missing") return c.gone;
    if (episode.position !== null) return c.leftAt(formatClock(episode.position));
    return episode.watched ? c.watched : c.ready;
  };
  return { episode, text: own.length > 1 ? m.player.coming.of(short(episode.title), said()) : said() };
}

export const goesOn = (episode: Pick<Episode, "position"> | null): boolean => episode !== null && episode.position !== null;

/** What a row of the list says beside its name: `41:12 / 57:03`, or nothing measured. */
export function placeOf({ position, duration }: Pick<Episode, "position" | "duration">): string | null {
  if (position === null) return null;
  return duration === null ? formatClock(position) : `${formatClock(position)} / ${formatClock(duration)}`;
}

/** 0–1, or `null` while nobody knows. */
export const setupShare = (step: PlayerStep | null): number | null => (step?.phase === "engine" && step.total > 0 ? Math.min(1, step.done / step.total) : null);

export type SetupState = keyof Messages["player"]["settings"]["state"];

export function setupState(state: PlayerState): SetupState {
  if (state.step !== null) return "setup";
  if (state.ready) return "ready";
  if (!state.available) return "unavailable";
  return state.problem !== null ? "failed" : "missing";
}

// ── Languages ─────────────────────────────────────────────────────────────

/** The interface's own language, whatever it is. */
export const APP = "app";
/** No subtitles. */
export const NONE = "none";
/** Mirrors `LANGUAGES` of `media/player/model.rs`. */
export const LANGUAGES: readonly string[] = [
  "tr", "en", "ar", "az", "bg", "bn", "bs", "ca", "cs", "da", "de", "el", "es", "et", "eu", "fa", "fi", "fil", "fr", "gl", "he", "hi", "hr", "hu", "hy", "id", "is", "it", "ja", "ka", "kk", "kn", "ko",
  "la", "lt", "lv", "mk", "ml", "ms", "nl", "no", "pl", "pt", "ro", "ru", "sk", "sl", "sq", "sr", "sv", "ta", "te", "th", "uk", "ur", "vi", "zh",
];

interface Option {
  value: string;
  label: string;
}

/** By their names in the interface's language, in its alphabet. `tag`: `tr-TR`, `en-US`. */
export function languageOptions(tag: string): Option[] {
  const names = new Intl.DisplayNames([tag], { type: "language" });
  const named = LANGUAGES.map((value) => {
    const name = names.of(value) ?? value;
    return { value, label: name.charAt(0).toLocaleUpperCase(tag) + name.slice(1) };
  });
  return named.sort((a, b) => a.label.localeCompare(b.label, tag));
}

/** The first choice's list. `off`: subtitles can be off, sound cannot. */
export function firstOptions(languages: readonly Option[], app: string, off: boolean, m: Messages): Option[] {
  const s = m.player.settings;
  return [{ value: "", label: s.asFile }, ...(off ? [{ value: NONE, label: s.off }] : []), { value: APP, label: s.appLanguage(app) }, ...languages];
}

/** The second one's: without the first, and nothing to pick when there is no first language. */
export function secondOptions(languages: readonly Option[], app: string, chosen: readonly string[], m: Messages): Option[] {
  const s = m.player.settings;
  return [{ value: "", label: s.noSecond }, { value: APP, label: s.appLanguage(app) }, ...languages].filter((option) => option.value === "" || option.value !== chosen[0]);
}

export const picksLanguage = (chosen: readonly string[]): boolean => chosen[0] !== undefined && chosen[0] !== NONE;

export function withFirst(chosen: readonly string[], first: string): string[] {
  if (first === "" || first === NONE) return first === "" ? [] : [NONE];
  const second = chosen[1];
  return second === undefined || second === first ? [first] : [first, second];
}

export function withSecond(chosen: readonly string[], second: string): string[] {
  const first = chosen[0];
  if (first === undefined) return [];
  return second === "" ? [first] : [first, second];
}
