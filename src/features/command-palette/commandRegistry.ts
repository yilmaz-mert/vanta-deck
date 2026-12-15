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
import { getT } from "@/i18n";

export interface PaletteCommand {
  /** Unique across all providers, e.g. `nav:library`. */
  id: string;
  title: string;
  /** Group heading; groups appear in `GROUP_ORDER`, unknown groups after them. */
  group: string;
  icon: LucideIcon;
  /** Extra search terms. */
  keywords?: readonly string[];
  /** Display-only key hint, e.g. `["Ctrl", "K"]`. */
  shortcut?: readonly string[];
  perform: () => void | Promise<void>;
}

export type CommandProvider = () => readonly PaletteCommand[];


const providers = new Map<string, CommandProvider>();

/** Registers (or replaces, by id) a provider. */
export function registerCommandProvider(id: string, provider: CommandProvider): void {
  providers.set(id, provider);
}

/** Current commands grouped and ordered for display (navigation and window groups first). */
export function collectCommandGroups(): Array<{ group: string; commands: PaletteCommand[] }> {
  const byGroup = new Map<string, PaletteCommand[]>();
  for (const provider of providers.values()) {
    for (const command of provider()) {
      const list = byGroup.get(command.group);
      if (list) list.push(command);
      else byGroup.set(command.group, [command]);
    }
  }
  const { groups } = getT().shell.palette;
  const order: readonly string[] = [groups.navigation, groups.window];
  const rank = (group: string) => {
    const i = order.indexOf(group);
    return i === -1 ? order.length : i;
  };
  return [...byGroup.entries()]
    .map(([group, commands]) => ({ group, commands }))
    .sort((a, b) => rank(a.group) - rank(b.group));
}
