import type { Messages } from "../tr/index.ts";

export const overview: Messages["overview"] = {
  title: "Overview",
  description: "Your games, downloads, backups and system at a glance.",
  cloud: {
    disconnected: "Google Drive not connected",
    reading: "Reading…",
    noLocation: "No save location",
    pending: "New save, waiting for backup",
    never: "Not backed up yet",
    backedUp: (ago: string) => `Backed up ${ago}`,
  },
  hero: {
    emptyTitle: "Your library is empty",
    emptyBody:
      "Once you add a game folder, your last played game shows up here with its playtime and backup status, ready to launch in one click.",
    openLibrary: "Open library",
    lastPlayed: "Last played",
    featured: "Featured",
    runningNow: "Running now",
    totalTime: "Total time",
    notPlayed: "Not played yet",
    details: "Details",
  },
  activity: {
    status: (downloads: number, installing: string | null) =>
      [downloads > 0 ? `${downloads} ${downloads === 1 ? "download" : "downloads"} running` : "", installing === null ? "" : `installing ${installing}`].filter(Boolean).join(", "),
  },
  recent: {
    played: "Recently played",
    added: "Recently added",
    library: "Library",
    count: (games: string, size: string | null) => {
      const n = games === "1" ? "1 game" : `${games} games`;
      return size === null ? n : `${n} · ${size}`;
    },
  },
  quiet: {
    drives: "Drives",
    free: (bytes: string) => `${bytes} free`,
    driveLine: (mount: string, percent: string, drives: number) => `${mount} · ${percent}% used${drives > 1 ? ` · ${drives} drives` : ""}`,
    care: "Maintenance",
    cleanable: "can be cleaned",
    cloud: "Cloud Save",
    notConnected: "Not connected",
    connect: "Connect Google Drive",
    desktopOnly: "Works on desktop",
    pending: (n: string) => `${n} waiting`,
    upToDate: "Up to date",
    connected: "Connected",
    noneTracked: "no games tracked",
    cloudLine: (games: string, ago: string) => `${games} ${games === "1" ? "game" : "games"} · ${ago}`,
    downloads: "Downloads",
    idle: "Idle",
    noDownloads: "no downloads",
    downloading: (n: string) => `${n} downloading`,
    installing: "Installing",
  },
  repacks: {
    title: "Latest in the catalog",
    seeAll: "See all",
    noSources: "No catalog sources yet. Add a JSON catalog address and the newest games show up here.",
    addSource: "Add source",
    reading: "Reading…",
    empty: "The catalogs have no games to show.",
    total: (count: string) => `${count} games in the catalog`,
    openIn: (title: string) => `Open ${title} in the Game Catalog`,
    open: "Open",
  },
};
