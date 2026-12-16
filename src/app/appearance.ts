/**
 * Appearance of this window. Rust (`core::appearance`) is the source of
 * truth: it paints the windows before the app loads and broadcasts changes,
 * so `main` and the tray widget stay in step.
 *
 * `initAppearance()` once per window, before the first render.
 */
import { create } from "zustand";
import { accentColors } from "@/lib/contrast";
import { getT, isLocale, type Locale, resolveLocale, setLocale } from "@/i18n";
import {
  type Appearance,
  type DarkPalette,
  errorMessage,
  events,
  ipc,
  type Language,
  type LightPalette,
  type ThemeMode,
  type UiFont,
  type UiScale,
} from "@/lib/tauri";
import { notify } from "./notices";

export const THEME_MODES: readonly ThemeMode[] = ["system", "dark", "light"];
export const UI_SCALES: readonly UiScale[] = ["compact", "default", "comfortable"];
export const LANGUAGES: readonly Language[] = ["system", "tr", "en"];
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

/** Presets of the light theme before 14.1, one deep tone for everything: kept choices move to their bright fill. */
const FORMER_LIGHT_PRESETS: Record<string, string> = { "#0f766e": "#14b8a6", "#15803d": "#22c55e", "#a16207": "#f59e0b" };

export const DEFAULT_APPEARANCE: Appearance = {
  mode: "dark",
  darkPalette: "vanta",
  lightPalette: "daylight",
  accentDark: null,
  accentLight: null,
  font: "geist",
  scale: "default",
  language: "system",
};

export const isHexColor = (value: string) => /^#[0-9a-f]{6}$/i.test(value);

const hexOrNull = (value: unknown): string | null => (typeof value === "string" && isHexColor(value) ? value : null);

function pick<K extends string>(allowed: Record<K, string> | readonly K[], value: unknown, fallback: K): K {
  if (typeof value !== "string") return fallback;
  const ok = Array.isArray(allowed) ? allowed.includes(value) : Object.hasOwn(allowed, value);
  return ok ? (value as K) : fallback;
}

/** Narrows data from outside the type system, field by field. */
export function parseAppearance(value: unknown): Appearance {
  const v: Record<string, unknown> = typeof value === "object" && value !== null ? { ...value } : {};
  const d = DEFAULT_APPEARANCE;
  const accentLight = hexOrNull(v.accentLight);
  return {
    mode: pick(THEME_MODES, v.mode, d.mode),
    darkPalette: pick(DARK_PALETTES, v.darkPalette, d.darkPalette),
    lightPalette: pick(LIGHT_PALETTES, v.lightPalette, d.lightPalette),
    accentDark: hexOrNull(v.accentDark),
    accentLight: accentLight === null ? null : (FORMER_LIGHT_PRESETS[accentLight] ?? accentLight),
    font: pick(FONT_LABELS, v.font, d.font),
    scale: pick(UI_SCALES, v.scale, d.scale),
    language: pick(LANGUAGES, v.language, d.language),
  };
}

const systemDark = window.matchMedia("(prefers-color-scheme: dark)");

/** The language "System" stands for: Rust reads Windows' (`core::appearance`). */
export const systemLocale: Locale = isLocale(window.__VANTA_SYSTEM_LOCALE__)
  ? window.__VANTA_SYSTEM_LOCALE__
  : navigator.language.toLowerCase().startsWith("tr")
    ? "tr"
    : "en";

/**
 * Gives an element that carries `data-palette` (<html>, or a preview) the
 * picked accent, fitted to that palette's surfaces (`accentColors`); `null`
 * leaves it the palette's own colours.
 *
 * Palette and accent change in one step. Reading the new surfaces makes the
 * browser style the page once with the old accent still on it; with transitions
 * on, button fills would set off from there. They are off until the final
 * colours are in place.
 */
export function paintAccent(element: HTMLElement, accent: string | null, dark: boolean): void {
  const root = document.documentElement;
  root.dataset.repainting = "";
  const style = getComputedStyle(element);
  const surfaces = ["--canvas", "--surface", "--elevated"].map((token) => style.getPropertyValue(token).trim()).filter(isHexColor);
  const colors = accent === null ? null : accentColors(accent, surfaces, dark);
  const overrides: Record<string, string | undefined> = {
    "--brand": colors?.ink,
    "--brand-strong": colors?.fill,
    "--brand-strong-hover": colors?.fillHover,
    "--brand-control": colors?.control,
    "--primary-foreground": colors?.onFill,
  };
  for (const [token, value] of Object.entries(overrides)) {
    if (value) element.style.setProperty(token, value);
    else element.style.removeProperty(token);
  }
  // Styles the page with the final colours now, so turning transitions back on starts none.
  void root.offsetWidth;
  delete root.dataset.repainting;
}

/** The palette and accent on <html>: Rust echoes every change, and the same colours need no second painting. */
let painted: string | null = null;

function apply(a: Appearance): void {
  setLocale(resolveLocale(a.language, systemLocale));
  const root = document.documentElement;
  const dark = a.mode === "dark" || (a.mode === "system" && systemDark.matches);
  root.dataset.font = a.font;
  const palette = dark ? a.darkPalette : a.lightPalette;
  const accent = dark ? a.accentDark : a.accentLight;
  const look = `${palette} ${accent ?? ""}`;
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
