/** What the palette lists, and in which order. No Tauri/React import, so `pnpm test` runs it. */

interface Listed {
  title: string;
  group: string;
  keywords?: readonly string[];
  whenEmpty?: "top" | "hidden";
}

export interface ListedGroup<C> {
  group: string;
  commands: C[];
}

/** How well a title (or a search term) answers what was typed; 0 = not at all. */
export type Score = (title: string, search: string, keywords: string[]) => number;

function grouped<C extends Listed>(commands: readonly C[]): ListedGroup<C>[] {
  const byGroup = new Map<string, C[]>();
  for (const command of commands) {
    const list = byGroup.get(command.group);
    if (list) list.push(command);
    else byGroup.set(command.group, [command]);
  }
  return [...byGroup].map(([group, list]) => ({ group, commands: list }));
}

/**
 * Nothing typed: the group with `top` commands, then `order`, then the rest.
 * Typed: every command that answers, the best answers and their groups first;
 * of equal ones (a game's name is in "Oyna", "Yedekle"…) the same order decides.
 */
export function listCommands<C extends Listed>(commands: readonly C[], search: string, order: readonly string[], score: Score): ListedGroup<C>[] {
  const top = new Set(commands.filter((c) => c.whenEmpty === "top").map((c) => c.group));
  const rank = (group: string) => (top.has(group) ? -1 : order.includes(group) ? order.indexOf(group) : order.length);
  if (search.trim() === "") {
    return grouped(commands.filter((c) => c.whenEmpty !== "hidden")).sort((a, b) => rank(a.group) - rank(b.group));
  }
  const scores = new Map<C, number>();
  for (const command of commands) {
    const points = score(command.title, search, [...(command.keywords ?? []), command.group]);
    if (points > 0) scores.set(command, points);
  }
  const of = (command: C | undefined) => (command && scores.get(command)) ?? 0;
  const found = [...scores.keys()].sort((a, b) => of(b) - of(a));
  return grouped(found).sort((a, b) => of(b.commands[0]) - of(a.commands[0]) || rank(a.group) - rank(b.group));
}
