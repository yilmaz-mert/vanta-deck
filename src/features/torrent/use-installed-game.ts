import { useEffect, useState } from "react";
import { useLibrary } from "@/app/library";
import { gameIn } from "./library-game";

/** The library's list follows its answer a moment later. */
const LIST_FOLLOWS_MS = 1500;

/**
 * The id of the library's game installed in `folder` from a download called
 * `name`; `null` = none, `undefined` = there is no folder or the library is not
 * read yet. `answered` = the id the library gave for it: it counts while it is
 * in the list, and for a moment before the list has it.
 */
export function useInstalledGame(folder: string | null, name: string, answered: string | null = null): string | null | undefined {
  const found = useLibrary((s): string | null | undefined => {
    if (folder === null || s.load !== "ready") return undefined;
    if (answered !== null && s.games.some((g) => g.id === answered)) return answered;
    return gameIn(s.games, folder, name)?.id ?? null;
  });
  const waits = answered !== null && found === null;
  const [waited, setWaited] = useState(false);
  useEffect(() => {
    if (!waits) return;
    const timer = window.setTimeout(() => setWaited(true), LIST_FOLLOWS_MS);
    return () => {
      window.clearTimeout(timer);
      setWaited(false);
    };
  }, [waits]);
  return waits && !waited ? answered : found;
}
