/**
 * Appearance of this window. Rust (`core::appearance`) is the source of
 * truth: it paints the windows before the app loads and broadcasts changes,
 * so `main` and the tray widget stay in step.
 *
 * `initAppearance()` once per window, before the first render.
 */
import { create } from "zustand";
import { darkenedFor, readableOn } from "@/lib/contrast";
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

/** Ready-made accent dots. These are user data (stored as hex), not tokens; names in `settings.appearance.accents`. */
export const ACCENT_PRESETS = [
  { id: "indigo", hex: "#7c6cff" },
  { id: "blue", hex: "#3b82f6" },
  { id: "teal", hex: "#14b8a6" },
  { id: "green", hex: "#22c55e" },
  { id: "amber", hex: "#f59e0b" },
  { id: "rose", hex: "#f43f5e" },
] as const;

export const DEFAULT_APPEARANCE: Appearance = {
  mode: "dark",
  darkPalette: "vanta",
  lightPalette: "daylight",
  accent: null,
  font: "geist",
  scale: "default",
  language: "system",
};

export const isHexColor = (value: string) => /^#[0-9a-f]{6}$/i.test(value);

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
    accent: typeof v.accent === "string" && isHexColor(v.accent) ? v.accent : null,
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
 * The picked accent as text, icons and the focus ring use it: on a light
 * palette it is darkened until it reads on that palette's surfaces. Filled
 * buttons keep the colour as picked (`--brand-strong`).
 */
function accentInk(accent: string, root: HTMLElement): string {
  const style = getComputedStyle(root);
  const behind = ["--canvas", "--surface", "--elevated"].map((token) => style.getPropertyValue(token).trim()).filter(isHexColor);
  return darkenedFor(accent, behind);
}

function apply(a: Appearance): void {
  setLocale(resolveLocale(a.language, systemLocale));
  const root = document.documentElement;
  const dark = a.mode === "dark" || (a.mode === "system" && systemDark.matches);
  root.dataset.palette = dark ? a.darkPalette : a.lightPalette;
  root.dataset.font = a.font;
  const overrides: Record<string, string | null> = {
    "--brand": a.accent && (dark ? a.accent : accentInk(a.accent, root)),
    "--brand-strong": a.accent,
    "--brand-strong-hover": a.accent && `color-mix(in srgb, ${a.accent} 86%, black)`,
    "--primary-foreground": a.accent && readableOn(a.accent),
  };
  for (const [token, value] of Object.entries(overrides)) {
    if (value) root.style.setProperty(token, value);
    else root.style.removeProperty(token);
  }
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
  useAppearance.setState({ appearance });
  apply(appearance);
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
