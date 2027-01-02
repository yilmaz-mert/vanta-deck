/** The tabs of what is watched, the same in the library and in the catalog. Pure: also run by `pnpm test`. */
export const TABS = ["all", "film", "series", "anime"] as const;
export type MediaTab = (typeof TABS)[number];

/** Anime has a tab of its own, its films too: the other two are without it. */
export const ofTab = <T extends { kind: "film" | "series"; anime: boolean }>(titles: readonly T[], tab: MediaTab): T[] =>
  titles.filter((t) => tab === "all" || (tab === "anime" ? t.anime : !t.anime && t.kind === tab));
