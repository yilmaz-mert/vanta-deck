/**
 * Appearance of this window. Rust (`core::appearance`) is the source of
 * truth: it paints the windows before the app loads and broadcasts changes,
 * so `main` and the tray widget stay in step.
 *
 * `initAppearance()` once per window, before the first render.
 */
import { create } from "zustand";
import {
  type Appearance,
  type DarkPalette,
  errorMessage,
  events,
  ipc,
  type LightPalette,
  type ThemeMode,
  type UiFont,
  type UiScale,
} from "@/lib/tauri";
import { notify } from "./notices";

export const MODE_LABELS: Record<ThemeMode, string> = { system: "Sistem", dark: "Koyu", light: "Açık" };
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
export const SCALE_LABELS: Record<UiScale, string> = { compact: "Kompakt", default: "Varsayılan", comfortable: "Rahat" };

/** Ready-made accent dots. These are user data (stored as hex), not tokens. */
export const ACCENT_PRESETS: ReadonlyArray<{ name: string; hex: string }> = [
  { name: "İndigo", hex: "#7c6cff" },
  { name: "Mavi", hex: "#3b82f6" },
  { name: "Turkuaz", hex: "#14b8a6" },
  { name: "Yeşil", hex: "#22c55e" },
  { name: "Kehribar", hex: "#f59e0b" },
  { name: "Gül", hex: "#f43f5e" },
];

export const DEFAULT_APPEARANCE: Appearance = {
  mode: "dark",
  darkPalette: "vanta",
  lightPalette: "daylight",
  accent: null,
  font: "geist",
  scale: "default",
};

export const isHexColor = (value: string) => /^#[0-9a-f]{6}$/i.test(value);

function pick<K extends string>(labels: Record<K, string>, value: unknown, fallback: K): K {
  return typeof value === "string" && Object.hasOwn(labels, value) ? (value as K) : fallback;
}

/** Narrows data from outside the type system, field by field. */
export function parseAppearance(value: unknown): Appearance {
  const v: Record<string, unknown> = typeof value === "object" && value !== null ? { ...value } : {};
  const d = DEFAULT_APPEARANCE;
  return {
    mode: pick(MODE_LABELS, v.mode, d.mode),
    darkPalette: pick(DARK_PALETTES, v.darkPalette, d.darkPalette),
    lightPalette: pick(LIGHT_PALETTES, v.lightPalette, d.lightPalette),
    accent: typeof v.accent === "string" && isHexColor(v.accent) ? v.accent : null,
    font: pick(FONT_LABELS, v.font, d.font),
    scale: pick(SCALE_LABELS, v.scale, d.scale),
  };
}

/** Black or white, whichever reads better on `hex` (one of them is always ≥4.5:1). */
function readableOn(hex: string): string {
  const [r = 0, g = 0, b = 0] = [1, 3, 5].map((i) => {
    const c = Number.parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  const luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return 1.05 / (luminance + 0.05) >= (luminance + 0.05) / 0.05 ? "#ffffff" : "#000000";
}

const systemDark = window.matchMedia("(prefers-color-scheme: dark)");

function apply(a: Appearance): void {
  const root = document.documentElement;
  const dark = a.mode === "dark" || (a.mode === "system" && systemDark.matches);
  root.dataset.palette = dark ? a.darkPalette : a.lightPalette;
  root.dataset.font = a.font;
  const overrides: Record<string, string | null> = {
    "--brand": a.accent,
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
    notify({ tone: "error", title: "Görünüm kaydedilemedi", message: errorMessage(e) });
  }
}
