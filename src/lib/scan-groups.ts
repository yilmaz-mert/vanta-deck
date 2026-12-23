/**
 * How the scan preview sorts what a scan found: the games, and one line each for
 * what may be one and what looks like a program. Nothing is left out. Pure (no Tauri or React
 * import): `scripts/scan-groups.test.mjs` loads it.
 */
import type { ScanCandidate } from "./tauri.ts";

type Judged = Pick<ScanCandidate, "installDir" | "alreadyAdded" | "verdict">;

/** Only the games are listed; the other two are counted until the user asks to see them. */
export type ScanGroup = "games" | "unsure" | "not";

/** A candidate's place in the preview. Set once, when the scan answers: ticking moves no row. */
export interface Placed<C extends Judged = Judged> {
  candidate: C;
  group: ScanGroup;
  include: boolean;
}

/** A game of the library stays with the games, whatever its files look like. */
function groupOf({ alreadyAdded, verdict }: Judged): ScanGroup {
  if (alreadyAdded || verdict === "sure") return "games";
  return verdict === "unsure" ? "unsure" : "not";
}

/**
 * Every candidate with its group, the sure games ticked. `installed`: the folder
 * of a game that was just installed; the only thing in it is that game, even
 * when no file says so.
 */
export function place<C extends Judged>(candidates: readonly C[], installed: boolean): Placed<C>[] {
  const open = candidates.filter((c) => !c.alreadyAdded);
  const only = installed && open.length === 1 && candidates.every((c) => c.verdict !== "sure") ? open[0] : undefined;
  return candidates.map((candidate) => {
    const group = candidate === only ? "games" : groupOf(candidate);
    return { candidate, group, include: group === "games" && !candidate.alreadyAdded };
  });
}

/** The rows of each group. The library's own games stand after the ones that can be added. */
export function groupRows<R extends Placed>(rows: readonly R[]): Record<ScanGroup, R[]> {
  const groups: Record<ScanGroup, R[]> = { games: [], unsure: [], not: [] };
  for (const row of rows) if (!row.candidate.alreadyAdded) groups[row.group].push(row);
  groups.games.push(...rows.filter((r) => r.candidate.alreadyAdded));
  return groups;
}

/** "Select all" means the games: the others are picked one by one. */
export function withGames<R extends Placed>(rows: readonly R[], include: boolean): R[] {
  return rows.map((row) => (!row.candidate.alreadyAdded && row.group === "games" ? { ...row, include } : row));
}

/**
 * `rows` after games were added while the preview is open; `exes`: the library's
 * programs, lower-case. By the folder: the user may have picked an exe that the row does not offer.
 */
export function markAdded<R extends Placed>(rows: readonly R[], exes: ReadonlySet<string>): R[] {
  const paths = [...exes];
  return rows.map((row) => {
    const folder = `${row.candidate.installDir.toLowerCase()}\\`;
    return row.candidate.alreadyAdded || !paths.some((path) => path.startsWith(folder)) ? row : { ...row, include: false, candidate: { ...row.candidate, alreadyAdded: true } };
  });
}

/** The names of the first few loose exes (`ScanReport.looseExes`), and how many more there are. */
export function nameSome(paths: readonly string[], most = 3): { names: string; more: number } {
  const names = paths.slice(0, most).map((path) => path.slice(path.lastIndexOf("\\") + 1));
  return { names: names.join(", "), more: paths.length - names.length };
}

export interface ScanLayout {
  /** The installed game is not told for sure: what may be it comes before what the library has. */
  unsureFirst: boolean;
  /** Which of the two lower groups are unfolded. */
  open: Record<"unsure" | "not", boolean>;
}

/**
 * How the preview starts. In the folder of a game that was just installed
 * (`installed`) what may be it is in sight, also beside a sure game: the library
 * asks because it could not tell which of them was installed. With no sure one
 * it comes first.
 */
export function startLayout(rows: readonly Placed[], installed: boolean): ScanLayout {
  const { games, unsure, not } = groupRows(rows);
  const pick = installed && unsure.length > 0;
  return {
    unsureFirst: pick && !games.some((r) => !r.candidate.alreadyAdded),
    open: {
      unsure: pick,
      not: installed && not.length > 0 && games.length + unsure.length === 0,
    },
  };
}
