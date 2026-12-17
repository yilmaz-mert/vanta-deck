/**
 * The colours a palette element shows, shared by the app's windows, the
 * preview in Settings and the splash (which loads neither React nor a store).
 */
import { accentColors, companionTone } from "./contrast";

export const isHexColor = (value: string) => /^#[0-9a-f]{6}$/i.test(value);

const hexOrNull = (value: unknown): string | null => (typeof value === "string" && isHexColor(value) ? value : null);

/** Presets of the light theme before 14.1, one deep tone for everything: kept choices move to their bright fill. */
const FORMER_LIGHT_PRESETS: Record<string, string> = { "#0f766e": "#14b8a6", "#15803d": "#22c55e", "#a16207": "#f59e0b" };

/** A stored accent (`accentDark`, `accentLight`), or `null` for the palette's own. */
export function readAccent(value: unknown, theme: "dark" | "light"): string | null {
  const accent = hexOrNull(value);
  return accent !== null && theme === "light" ? (FORMER_LIGHT_PRESETS[accent] ?? accent) : accent;
}

/**
 * Gives an element that carries `data-palette` (<html>, or a preview) the
 * picked accent, fitted to that palette's surfaces (`accentColors`), and the
 * download colour that stands apart from it; `null` leaves it the palette's
 * own colours.
 *
 * Palette and accent change in one step. Reading the new surfaces makes the
 * browser style the page once with the old accent still on it; with transitions
 * on, button fills would set off from there. They are off until the final
 * colours are in place.
 */
export function paintAccent(element: HTMLElement, accent: string | null, dark: boolean): void {
  const root = document.documentElement;
  root.dataset.repainting = "";
  // The last accent's colour must not be read as the palette's own.
  element.style.removeProperty("--work-download");
  const style = getComputedStyle(element);
  const token = (name: string) => style.getPropertyValue(name).trim();
  const surfaces = ["--canvas", "--surface", "--elevated"].map(token).filter(isHexColor);
  const colors = accent === null ? null : accentColors(accent, surfaces, dark);
  const download = token("--work-download");
  const overrides: Record<string, string | undefined> = {
    "--brand": colors?.ink,
    "--brand-strong": colors?.fill,
    "--brand-strong-hover": colors?.fillHover,
    "--brand-control": colors?.control,
    "--primary-foreground": colors?.onFill,
    "--work-download": colors && isHexColor(download) ? companionTone(colors.ink, download, surfaces, dark) : undefined,
  };
  for (const [name, value] of Object.entries(overrides)) {
    if (value) element.style.setProperty(name, value);
    else element.style.removeProperty(name);
  }
  // Styles the page with the final colours now, so turning transitions back on starts none.
  void root.offsetWidth;
  delete root.dataset.repainting;
}
