/**
 * Appearance of this window. Rust (`core::appearance`) is the source of
 * truth: it paints the windows before the app loads and broadcasts changes,
 * so `main` and the tray widget stay in step.
 *
 * `initAppearance()` once per window, before the first render.
 */
import { create } from "zustand";
import { paintAccent, readAccent } from "@/lib/palette";
import { getT, isLocale, type Locale, resolveLocale, setLocale } from "@/i18n";
import {
  type Appearance,
  type DarkPalette,
  errorMessage,
  events,
  type InkStyle,
  ipc,
  type Language,
  type LightPalette,
  type SplashFinish,
  type ThemeMode,
  type UiFont,
  type UiScale,
} from "@/lib/tauri";
import { notify } from "./notices";

export const THEME_MODES: readonly ThemeMode[] = ["system", "dark", "light"];
export const UI_SCALES: readonly UiScale[] = ["compact", "default", "comfortable"];
export const LANGUAGES: readonly Language[] = ["system", "tr", "en"];
export const INK_STYLES: readonly InkStyle[] = ["mono", "tinted"];
export const SPLASH_FINISHES: readonly SplashFinish[] = ["absorb", "wet"];
/** Palette names are proper names: the same in every language. */
export const DARK_PALETTES: Record<DarkPalette, string> = {
  vanta: "Vanta",
  "abyssal-aqua": "Abyssal Aqua",
  obsidian: "Obsidian (OLED)",
  "tokyo-night": "Tokyo Night",
  "catppuccin-mocha": "Catppuccin Mocha",
  "nord-slate": "Nord Slate",
  "carbon-amber": "Carbon Amber",
  "emerald-night": "Emerald Night",
};
export const LIGHT_PALETTES: Record<LightPalette, string> = {
  daylight: "Daylight",
  "glacier-glass": "Glacier Glass",
  "warm-paper": "Warm Paper",
  "arctic-mist": "Arctic Mist",
  "slate-light": "Slate Light",
  "catppuccin-latte": "Catppuccin Latte",
};
export const FONT_LABELS: Record<UiFont, string> = { geist: "Geist", inter: "Inter", system: "System UI" };

/**
 * Ready-made accent dots: the tone of a filled button; `accentColors` finds
 * the deeper one for text and icons. These are user data (stored as hex), not
 * tokens; names in `settings.appearance.accents`.
 */
export const ACCENT_PRESETS = [
  { id: "indigo", dark: "#7c6cff", light: "#4f46e5" },
  { id: "blue", dark: "#3b82f6", light: "#2563eb" },
  { id: "teal", dark: "#14b8a6", light: "#14b8a6" },
  { id: "green", dark: "#22c55e", light: "#22c55e" },
  { id: "amber", dark: "#f59e0b", light: "#f59e0b" },
  { id: "rose", dark: "#f43f5e", light: "#e11d48" },
] as const;

/** A fresh install's (`Appearance::default` in Rust). */
export const DEFAULT_APPEARANCE: Appearance = {
  mode: "system",
  darkPalette: "obsidian",
  lightPalette: "warm-paper",
  accentDark: null,
  accentLight: null,
  font: "geist",
  scale: "default",
  language: "system",
  splash: true,
  splashFinish: "absorb",
  ink: "mono",
  paperTexture: true,
  pastelAccents: false,
};

function pick<K extends string>(allowed: Record<K, string> | readonly K[], value: unknown, fallback: K): K {
  if (typeof value !== "string") return fallback;
  const ok = Array.isArray(allowed) ? allowed.includes(value) : Object.hasOwn(allowed, value);
  return ok ? (value as K) : fallback;
}

/** Narrows data from outside the type system, field by field. */
export function parseAppearance(value: unknown): Appearance {
  const v: Record<string, unknown> = typeof value === "object" && value !== null ? { ...value } : {};
  const d = DEFAULT_APPEARANCE;
  return {
    mode: pick(THEME_MODES, v.mode, d.mode),
    darkPalette: pick(DARK_PALETTES, v.darkPalette, d.darkPalette),
    lightPalette: pick(LIGHT_PALETTES, v.lightPalette, d.lightPalette),
    accentDark: readAccent(v.accentDark, "dark"),
    accentLight: readAccent(v.accentLight, "light"),
    font: pick(FONT_LABELS, v.font, d.font),
    scale: pick(UI_SCALES, v.scale, d.scale),
    language: pick(LANGUAGES, v.language, d.language),
    splash: typeof v.splash === "boolean" ? v.splash : d.splash,
    splashFinish: pick(SPLASH_FINISHES, v.splashFinish, d.splashFinish),
    ink: pick(INK_STYLES, v.ink, d.ink),
    paperTexture: typeof v.paperTexture === "boolean" ? v.paperTexture : d.paperTexture,
    pastelAccents: typeof v.pastelAccents === "boolean" ? v.pastelAccents : d.pastelAccents,
  };
}

const systemDark = window.matchMedia("(prefers-color-scheme: dark)");

/** The language "System" stands for: Rust reads Windows' (`core::appearance`). */
export const systemLocale: Locale = isLocale(window.__VANTA_SYSTEM_LOCALE__)
  ? window.__VANTA_SYSTEM_LOCALE__
  : navigator.language.toLowerCase().startsWith("tr")
    ? "tr"
    : "en";

/** The palette and accent on <html>: Rust echoes every change, and the same colours need no second painting. */
let painted: string | null = null;

function apply(a: Appearance): void {
  setLocale(resolveLocale(a.language, systemLocale));
  const root = document.documentElement;
  const dark = a.mode === "dark" || (a.mode === "system" && systemDark.matches);
  root.dataset.font = a.font;
  root.dataset.ink = a.ink;
  root.toggleAttribute("data-paper", a.paperTexture && !dark);
  // Before the accent is fitted: a picked one is set apart from the pastel second colour.
  const pastel = a.pastelAccents && !dark;
  root.toggleAttribute("data-pastel", pastel);
  const palette = dark ? a.darkPalette : a.lightPalette;
  const accent = dark ? a.accentDark : a.accentLight;
  const look = `${palette} ${accent ?? ""} ${pastel}`;
  if (look === painted) return;
  painted = look;
  root.dataset.palette = palette;
  paintAccent(root, accent, dark);
}

interface AppearanceState {
  appearance: Appearance;
}

declare global {
  interface Window {
    /** Set by the window's initialization script (`core::appearance`). */
    __VANTA_APPEARANCE__?: unknown;
    /** Windows' display language if translated, else `en` (same script). */
    __VANTA_SYSTEM_LOCALE__?: unknown;
  }
}

export const useAppearance = create<AppearanceState>()(() => ({
  appearance: parseAppearance(window.__VANTA_APPEARANCE__),
}));

function set(appearance: Appearance): void {
  // The page first: whatever renders on the change then finds the new colours.
  apply(appearance);
  useAppearance.setState({ appearance });
}

let initialized = false;

export function initAppearance(): void {
  if (initialized) return;
  initialized = true;
  apply(useAppearance.getState().appearance);
  const syncVisibility = () => {
    document.documentElement.dataset.windowHidden = document.hidden ? "true" : "false";
  };
  syncVisibility();
  document.addEventListener("visibilitychange", syncVisibility);
  systemDark.addEventListener("change", () => apply(useAppearance.getState().appearance));
  // The injected value goes stale if the page reloads after a change.
  ipc.appearance
    .get()
    .then((a) => set(parseAppearance(a)))
    .catch(() => {});
  void events.onAppearanceChanged((payload) => set(parseAppearance(payload)));
}

/** Applies at once, then persists; a failed save restores the previous look. */
export async function changeAppearance(patch: Partial<Appearance>): Promise<void> {
  const previous = useAppearance.getState().appearance;
  const next = { ...previous, ...patch };
  set(next);
  try {
    await ipc.appearance.set(next);
  } catch (e) {
    set(previous);
    notify({ tone: "error", title: getT().settings.appearance.saveFailed, message: errorMessage(e) });
  }
}
