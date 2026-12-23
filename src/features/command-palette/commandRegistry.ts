/**
 * Command palette registry — the seam future modules plug into.
 *
 * A module adds commands by registering a *provider*: a function returning its
 * current commands. Providers run every time the palette opens, so titles can
 * reflect live state and the interface language. Modules never touch
 * the palette UI.
 *
 * ```ts
 * registerCommandProvider("library", () => games.map((g) => ({ id: `game:${g.id}`, … })));
 * ```
 */
import type { LucideIcon } from "lucide-react";

export interface PaletteCommand {
  /** Unique across all providers, e.g. `nav:library`. */
  id: string;
  title: string;
  /** Group heading. The order of the groups: `palette-order.ts`. */
  group: string;
  icon: LucideIcon;
  /** Extra search terms. */
  keywords?: readonly string[];
  /** Display-only key hint, e.g. `["Ctrl", "K"]`. */
  shortcut?: readonly string[];
  /** While nothing is typed: above the pages (`top`), or found only by searching (`hidden`). */
  whenEmpty?: "top" | "hidden";
  perform: () => void | Promise<void>;
}

export type CommandProvider = () => readonly PaletteCommand[];

const providers = new Map<string, CommandProvider>();

/** Registers (or replaces, by id) a provider. */
export function registerCommandProvider(id: string, provider: CommandProvider): void {
  providers.set(id, provider);
}

/** Every provider's commands as they are now. */
export function collectCommands(): PaletteCommand[] {
  return [...providers.values()].flatMap((provider) => provider());
}
