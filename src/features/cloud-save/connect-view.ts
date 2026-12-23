/**
 * What Cloud Save shows while Drive is not connected, and right after it was.
 * Pure (no React or Tauri import): `pnpm test` runs it under Node.
 */
import type { CloudSettings, CloudStatus, ConnectPhase } from "../../lib/tauri";

export interface ConnectView {
  /** The panel for everyone: the first visit, or a connection Google ended. `null`: only the guide. */
  panel: "first" | "lost" | null;
  /** Its button. `null`: no Google client is there to connect with. */
  button: "connect" | "retry" | "reconnect" | null;
  /** A consent at Google is open: how far it is. */
  waiting: ConnectPhase | null;
  /** The four steps to an own client: on the page, or folded at its bottom. */
  guide: "open" | "advanced";
}

export function connectView(
  status: Pick<CloudStatus, "connectionLost" | "connecting" | "builtInClient" | "clientConfigured">,
  tried: { busy: boolean; failed: boolean },
): ConnectView {
  const panel = status.connectionLost ? "lost" : status.builtInClient ? "first" : null;
  // Reconnecting works with whatever client the connection was made with, also a stored own one.
  const canConnect = panel !== null && (status.builtInClient || status.clientConfigured);
  return {
    panel,
    button: !canConnect ? null : tried.failed ? "retry" : panel === "lost" ? "reconnect" : "connect",
    // This window's own try is known here before Rust has told how far it is.
    waiting: status.connecting ?? (tried.busy ? "opening" : null),
    guide: canConnect ? "advanced" : "open",
  };
}

/** What became of the backups when the connection was lost: games that close are noted only while backups are automatic. */
export const lostText = (settings: Pick<CloudSettings, "autoBackup">): "lostNoted" | "lostKept" => (settings.autoBackup ? "lostNoted" : "lostKept");

/**
 * Saves of games that are not installed: a matter for after connecting. Not
 * hidden from someone who has some there, or who was connected before.
 */
export const showsArchives = (status: Pick<CloudStatus, "connected" | "connectionLost">, archives: number): boolean =>
  status.connected || status.connectionLost || archives > 0;

export interface AfterConnect {
  /** The line above the page. */
  line: "ready" | "readyManual" | null;
  /** What the empty library says. */
  empty: "plain" | "auto" | "manual";
}

/** An empty library says "ready" itself, so there is no line above it; until the library is read, neither is known. */
export function afterConnect(facts: { justConnected: boolean; autoBackup: boolean; library: "unread" | "empty" | "games" }): AfterConnect {
  const { justConnected, autoBackup, library } = facts;
  return {
    line: justConnected && library === "games" ? (autoBackup ? "ready" : "readyManual") : null,
    empty: !justConnected ? "plain" : autoBackup ? "auto" : "manual",
  };
}
