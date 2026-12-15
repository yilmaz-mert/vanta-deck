/**
 * Interface language. Rust (`core::appearance`) stores the choice
 * (`system` | `tr` | `en`) with the other appearance settings and hands the
 * webview the system's language before the first paint;
 * `src/app/appearance.ts` resolves it and calls {@link setLocale}.
 *
 * - Components read the dictionary with `const t = useT()` (re-render on a
 *   switch); code outside React reads {@link getT} at call time.
 * - `tr` is the source dictionary; every other language must have exactly
 *   its shape (`Messages`), so a missing key is a type error.
 * - Texts with values are functions, so each language builds its own
 *   grammar (English plurals, Turkish suffixes).
 *
 * Relative `.ts` imports only: Node's test runner loads this file too.
 */
import { create } from "zustand";
import { en } from "./en/index.ts";
import { type Messages, tr } from "./tr/index.ts";

export type { Messages };

/** The languages the interface is translated into. */
export type Locale = "tr" | "en";
/** What the user picked: a language, or Windows' own. */
export type Language = "system" | Locale;

export const LOCALES: readonly Locale[] = ["tr", "en"];
const DICTIONARIES: Record<Locale, Messages> = { tr, en };
/** Native names: shown the same in every language. */
export const LOCALE_NAMES: Record<Locale, string> = { tr: "Türkçe", en: "English" };

interface LocaleState {
  locale: Locale;
  m: Messages;
}

export const useLocale = create<LocaleState>()(() => ({ locale: "tr", m: tr }));

export const isLocale = (value: unknown): value is Locale => value === "tr" || value === "en";

export function resolveLocale(language: Language, system: Locale): Locale {
  return language === "system" ? system : language;
}

export function setLocale(locale: Locale): void {
  if (useLocale.getState().locale !== locale) useLocale.setState({ locale, m: DICTIONARIES[locale] });
  if (typeof document !== "undefined") document.documentElement.lang = locale;
}

/** The dictionary, re-rendering the component when the language changes. */
export const useT = (): Messages => useLocale((s) => s.m);

/** The dictionary now, for code outside React (stores, notices, helpers). */
export const getT = (): Messages => useLocale.getState().m;

export const getLocale = (): Locale => useLocale.getState().locale;

/** The BCP 47 tag `Intl` formats with. */
export const intlTag = (locale: Locale = getLocale()): string => (locale === "tr" ? "tr-TR" : "en-US");

// ── Locale-aware formatting (formatters cached per language) ─────────────

const cache = new Map<string, Intl.DateTimeFormat | Intl.RelativeTimeFormat | Intl.Collator | Intl.NumberFormat>();

function cached<T extends Intl.DateTimeFormat | Intl.RelativeTimeFormat | Intl.Collator | Intl.NumberFormat>(
  kind: string,
  options: object,
  make: (tag: string) => T,
): T {
  const tag = intlTag();
  const key = `${kind}|${tag}|${JSON.stringify(options)}`;
  let formatter = cache.get(key) as T | undefined;
  if (!formatter) {
    formatter = make(tag);
    cache.set(key, formatter);
  }
  return formatter;
}

export const dateFormat = (options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat =>
  cached("date", options, (tag) => new Intl.DateTimeFormat(tag, options));

export const relativeFormat = (options: Intl.RelativeTimeFormatOptions = { numeric: "auto" }): Intl.RelativeTimeFormat =>
  cached("relative", options, (tag) => new Intl.RelativeTimeFormat(tag, options));

export const collator = (options: Intl.CollatorOptions): Intl.Collator => cached("collator", options, (tag) => new Intl.Collator(tag, options));

/** `12.345` (tr) / `12,345` (en). */
export const formatCount = (n: number): string => cached("number", {}, (tag) => new Intl.NumberFormat(tag)).format(n);

/** A measured value with exactly `digits` decimals, ungrouped: `12,4` (tr) / `12.4` (en). */
export const formatDecimal = (n: number, digits: number): string => {
  const options = { minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: false };
  return cached("decimal", options, (tag) => new Intl.NumberFormat(tag, options)).format(n);
};

/** Case folding that is right for Turkish dotted/dotless i in both languages. */
export const lower = (text: string): string => text.toLocaleLowerCase(intlTag());
export const upper = (text: string): string => text.toLocaleUpperCase(intlTag());

/** English plural helper: `plural(1, "file", "files")`. */
export const plural = (n: number, one: string, many: string): string => (n === 1 ? one : many);
