/**
 * What to do with files dropped on the downloads page. Only a `.torrent`
 * file is ever offered to the preview dialog (which still asks for
 * confirmation); anything else is refused politely. Relative `.ts` imports
 * only: also run by Node's test runner (`pnpm test`).
 */
import { getT } from "../../i18n/index.ts";

export interface DropOutcome {
  /** The `.torrent` file to preview; the first one when several were dropped. */
  torrent: string | null;
  /** Dropped files that are not `.torrent` files. */
  rejected: string[];
  /** More than one `.torrent` was dropped: only the first is previewed. */
  extra: number;
}

export function isTorrentFile(path: string): boolean {
  return /\.torrent$/i.test(path.trim());
}

/** The file name without its folder, for messages. */
export function fileName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

export function classifyDrop(paths: readonly string[]): DropOutcome {
  const torrents = paths.filter(isTorrentFile);
  return {
    torrent: torrents[0] ?? null,
    rejected: paths.filter((p) => !isTorrentFile(p)),
    extra: Math.max(0, torrents.length - 1),
  };
}

/** The refusal text for dropped files that are not `.torrent` files. */
export function rejectionMessage(rejected: readonly string[]): string {
  const [first] = rejected;
  if (!first) return "";
  const name = fileName(first);
  const t = getT().torrent.notices;
  return rejected.length === 1 ? t.notTorrent(name) : t.notTorrents(name, rejected.length - 1);
}

/**
 * The folder and the drive of a download path: `D:\Downloads\Vanta Deck` →
 * mount `D:\`. `null` for paths without a drive letter.
 */
export function mountOf(path: string): string | null {
  const m = /^([A-Za-z]:)[\\/]?/.exec(path.trim());
  return m?.[1] ? `${m[1].toUpperCase()}\\` : null;
}
