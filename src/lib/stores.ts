/**
 * Pure rules of the stores a game came from (Step 16 F1 + F9). No Tauri or
 * React import, so `pnpm test` runs them under Node. Rust decides again
 * (`library::stores`, `cloud_save::paths`); these only show and word it.
 */
import type { Game, Origin, Source, Store, StoreFind, StoreGame, StoreState } from "./tauri.ts";

/** The order stores are listed in, everywhere. */
export const STORE_ORDER: readonly Store[] = ["steam", "epic", "gog", "ubisoft", "xbox"];

/** The store's own name: a proper noun, the same in every language. No logos. */
export const STORE_NAME: Record<Store, string> = {
  steam: "Steam",
  epic: "Epic Games",
  gog: "GOG",
  ubisoft: "Ubisoft Connect",
  xbox: "Xbox",
};

/** The short mark under a card: one mono word. */
export const STORE_SHORT: Record<Store, string> = {
  steam: "STEAM",
  epic: "EPIC",
  gog: "GOG",
  ubisoft: "UBISOFT",
  xbox: "XBOX",
};

/** Who packed a game of no store, as they write themselves. */
export const ORIGIN_NAME: Record<Origin, string> = {
  fitgirl: "FitGirl",
  dodi: "DODI",
  elamigos: "ElAmigos",
  kaos: "KaOs",
};

const isOrigin = (source: Source): source is Origin => source in ORIGIN_NAME;

/** Where a copy is from, by its own name; `other`: the word for it in the interface language. */
export function sourceName(source: Source, other: string): string {
  if (source === "other") return other;
  return isOrigin(source) ? ORIGIN_NAME[source] : STORE_NAME[source];
}

/** The same as the short mark under a card; `other` as it is to stand there. */
export function sourceShort(source: Source, other: string): string {
  if (source === "other") return other;
  // Latin names, the same in every language: not the interface's upper case.
  return isOrigin(source) ? ORIGIN_NAME[source].toUpperCase() : STORE_SHORT[source];
}

/** Which games the grid shows: one store, those of none (`other`), or all. */
export type StoreFilter = Store | "other" | "all";

export function filterByStore<G extends Pick<Game, "store">>(games: readonly G[], filter: StoreFilter): G[] {
  if (filter === "all") return [...games];
  return games.filter((g) => (filter === "other" ? g.store === null : g.store === filter));
}

export interface StoreSource {
  key: StoreFilter;
  count: number;
}

/**
 * The choices of the store menu: all, then each store with a game, then the
 * games of none. Fewer than two sources: no menu at all (`[]`).
 */
export function storeSources(games: readonly Pick<Game, "store">[]): StoreSource[] {
  const sources = ([...STORE_ORDER, "other"] as const)
    .map((key) => ({ key, count: filterByStore(games, key).length }))
    .filter((s) => s.count > 0);
  return sources.length < 2 ? [] : [{ key: "all", count: games.length }, ...sources];
}

/** A filter whose store has no game any more shows everything. */
export const effectiveFilter = (filter: StoreFilter, sources: readonly StoreSource[]): StoreFilter =>
  sources.some((s) => s.key === filter) ? filter : "all";

/** Stores whose games may start either through the store or from the `.exe`. */
export const hasStoreSwitch = (store: Store | null): store is "steam" | "epic" | "ubisoft" =>
  store === "steam" || store === "epic" || store === "ubisoft";

/**
 * An Xbox game lives in a package only Windows starts, moves and removes:
 * no store switch, no run as administrator, no launch arguments, no move.
 */
export const isPackaged = (game: Pick<Game, "store">): boolean => game.store === "xbox";

/** Whether the store (or Windows) starts this game rather than its `.exe`. */
export function startsThroughStore(game: Pick<Game, "store" | "launchViaSteam" | "launchViaStore" | "steamAppId">): boolean {
  if (game.store === "steam") return game.launchViaSteam && game.steamAppId !== null;
  if (game.store === "xbox") return true;
  return hasStoreSwitch(game.store) && game.launchViaStore;
}

/** Whom an awaited game is waited from, by its first word ("Epic"); `null`: Windows starts its `.exe`. */
export const awaitedFrom = (game: Parameters<typeof startsThroughStore>[0]): string | null =>
  game.store !== null && startsThroughStore(game) ? (STORE_NAME[game.store].split(" ")[0] ?? null) : null;

/** The store id worth showing: only a number (Steam, GOG, Ubisoft); never Epic's or Xbox's. */
export const shownStoreId = (game: Pick<Game, "storeId">): string | null =>
  game.storeId !== null && /^\d+$/.test(game.storeId) ? game.storeId : null;

// ── "Mağazalardan bul" ───────────────────────────────────────────────────

export const storeKey = (g: Pick<StoreGame, "store" | "storeId">): string => `${g.store}:${g.storeId}`;

/** A game is offered only with an `.exe` to add it with. */
export const isAddable = (g: Pick<StoreGame, "exeName">): boolean => g.exeName !== null;

export interface FindGroup {
  store: Store;
  state: StoreState | null;
  games: StoreGame[];
}

/** New games by store, and the stores with nothing new (for their one-line status). */
export function findGroups(find: StoreFind): { groups: FindGroup[]; quiet: StoreState[] } {
  const groups = STORE_ORDER.map((store) => ({
    store,
    state: find.stores.find((s) => s.store === store) ?? null,
    games: find.games.filter((g) => g.store === store),
  })).filter((g) => g.games.length > 0);
  const quiet = STORE_ORDER.flatMap((store) => find.stores.filter((s) => s.store === store && !groups.some((g) => g.store === store)));
  return { groups, quiet };
}

/** What is ticked when the preview opens: every new game that can be added. */
export const initialPicks = (find: StoreFind): Set<string> => new Set(find.games.filter(isAddable).map(storeKey));

// ── Saves in a store's own folder (F9) ───────────────────────────────────

export type StoreSave = "steam" | "ubisoft" | "xbox";

/** `<root:steam>/userdata/*\/620/remote` → `steam`; a save the store syncs itself. */
export function storeSaveOf(template: string): StoreSave | null {
  const t = template.replaceAll("\\", "/").toLowerCase();
  if (t.startsWith("<root:steam>/")) return "steam";
  if (t.startsWith("<root:ubisoft>/")) return "ubisoft";
  if (/\/packages\/[^/]+\/systemappdata\/wgs(\/|$)/.test(t)) return "xbox";
  return null;
}

/** The first store save among a game's paths. */
export const storeSaveOfPaths = (paths: readonly { template: string }[]): StoreSave | null =>
  paths.map((p) => storeSaveOf(p.template)).find((s) => s !== null) ?? null;

/**
 * A store save folder, short and with the store first, the account as `*`:
 * `Steam\userdata\*\620\remote`, `Ubisoft Connect\savegames\*\13504`,
 * `Xbox\Microsoft.Hibiki\wgs`. `null` for any other folder (shown whole).
 */
export function shortSavePath(template: string): string | null {
  const parts = template.replaceAll("\\", "/").split("/").filter((p) => p !== "");
  const head = parts[0]?.toLowerCase();
  const masked = (name: string, folder: string) => {
    const rest = parts.slice(1);
    const at = rest.findIndex((p) => p.toLowerCase() === folder);
    if (at >= 0 && at + 1 < rest.length) rest[at + 1] = "*";
    return [name, ...rest].join("\\");
  };
  if (head === "<root:steam>") return masked("Steam", "userdata");
  if (head === "<root:ubisoft>") return masked("Ubisoft Connect", "savegames");
  const pkg = parts.findIndex((p) => p.toLowerCase() === "packages");
  if (pkg >= 0 && parts[pkg + 2]?.toLowerCase() === "systemappdata" && parts[pkg + 3]?.toLowerCase() === "wgs") {
    const family = parts[pkg + 1] ?? "";
    // `Microsoft.Hibiki_8wekyb3d8bbwe` → `Microsoft.Hibiki`: the publisher id says nothing.
    return `Xbox\\${family.replace(/_[a-z0-9]{13}$/i, "")}\\wgs`;
  }
  return null;
}
