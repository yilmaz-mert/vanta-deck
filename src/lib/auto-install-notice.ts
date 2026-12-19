/**
 * Which "Kur ve unut" (Step 16.17) changes are announced, once: a chain that
 * reached its end, stopped, or turned out to need the repack's own wizard.
 * Pure (no Tauri/React import), so `pnpm test` runs it under Node.
 */
import type { AutoInstallView } from "./tauri.ts";

export type ChainNotice = "done" | "needsWizard" | "stopped";

/**
 * The notice a new list brings for one download: only when its chain just
 * reached the end, stopped or turned out to need the wizard. `before` is
 * `undefined` for a download the list did not hold yet.
 */
export function chainNotice(
  before: Pick<AutoInstallView, "stage" | "stop"> | null | undefined,
  after: Pick<AutoInstallView, "stage" | "stop"> | null,
): ChainNotice | null {
  if (after === null) return null;
  if (before && before.stage === after.stage && before.stop === after.stop) return null;
  switch (after.stage) {
    case "done":
    case "needsWizard":
    case "stopped":
      return after.stage;
    default:
      return null;
  }
}

/** Every notice the new list brings, by download; the first list after start announces nothing. */
export function chainNotices<T extends { id: number; autoInstall: Pick<AutoInstallView, "stage" | "stop"> | null }>(
  before: readonly T[] | null,
  after: readonly T[],
): { item: T; notice: ChainNotice }[] {
  if (before === null) return [];
  const old = new Map(before.map((item) => [item.id, item.autoInstall]));
  return after.flatMap((item) => {
    const notice = chainNotice(old.get(item.id), item.autoInstall);
    return notice ? [{ item, notice }] : [];
  });
}
