/**
 * What Settings holds: its tabs, and every setting the filter can find. A
 * setting's `id` is the `data-setting` of the element it scrolls to. Pure data
 * and matching, no components.
 */
import { Boxes, Clapperboard, CloudUpload, Download, Gamepad2, Keyboard, type LucideIcon, Palette, ServerCog, SquareTerminal } from "lucide-react";
import { DARK_PALETTES, LIGHT_PALETTES } from "@/app/appearance";
import type { SettingsTab } from "@/app/ui-store";
import type { Messages } from "@/i18n";

export const TABS: ReadonlyArray<{ id: SettingsTab; icon: LucideIcon }> = [
  { id: "appearance", icon: Palette },
  { id: "library", icon: Gamepad2 },
  { id: "cloud", icon: CloudUpload },
  { id: "catalog", icon: Boxes },
  { id: "downloads", icon: Download },
  { id: "player", icon: Clapperboard },
  { id: "services", icon: ServerCog },
  { id: "dev", icon: SquareTerminal },
  { id: "system", icon: Keyboard },
];

interface Setting {
  id: string;
  title: string;
  /** Also found by these: its options, its explanation. */
  more: readonly string[];
}

function settingsOf(tab: SettingsTab, m: Messages): readonly Setting[] {
  const s = m.settings;
  switch (tab) {
    case "appearance": {
      const a = s.appearance;
      return [
        { id: "language", title: a.language, more: ["Türkçe", "English"] },
        { id: "theme", title: a.themeMode, more: Object.values(a.modes) },
        { id: "palette", title: s.search.palette, more: [a.darkPalette, a.lightPalette, ...Object.values(DARK_PALETTES), ...Object.values(LIGHT_PALETTES), ...Object.values(a.paletteMeanings)] },
        { id: "accent", title: a.accent, more: [a.accentHint, a.customAccent, a.picker.title, a.picker.open, "pastel", ...Object.values(a.accents)] },
        { id: "font", title: a.font, more: [] },
        { id: "scale", title: a.scale, more: Object.values(a.scales) },
        { id: "paper", title: a.paper, more: [a.paperHint] },
        { id: "ink", title: a.ink, more: [a.inkHint, ...Object.values(a.inks)] },
        { id: "splash", title: a.splash, more: ["splash", a.splashPreview, a.splashHint] },
        { id: "splash-finish", title: a.splashFinish, more: Object.values(a.splashFinishes) },
        { id: "sidebar", title: s.interface.sidebarCollapsed, more: [s.interface.title] },
        { id: "brush-menu", title: s.interface.brushMenu, more: [s.interface.title, s.interface.brushMenuHint] },
      ];
    }
    case "library": {
      const l = s.library;
      return [
        { id: "tracking", title: l.tracking, more: [l.captureExternal] },
        { id: "steam-hours", title: l.steamHours, more: ["Steam", "playtime"] },
        {
          id: "game-mode",
          title: m.gameMode.title,
          more: [m.gameMode.section.auto, ...Object.values(m.gameMode.parts), m.gameMode.choices.highPerformance, "DPI", "game mode", "oyun modu"],
        },
        { id: "steamgriddb", title: "SteamGridDB", more: [l.sgdbNoKey, l.sgdbBody] },
        { id: "stores", title: m.library.stores.settingsTitle, more: [m.library.findStores, "Steam", "Epic Games", "GOG", "Ubisoft Connect", "Xbox"] },
        { id: "scan-roots", title: l.scannedFolders, more: [l.addFolder, l.rescan, l.ignoredFolders] },
      ];
    }
    case "cloud": {
      const c = m.cloud.settings;
      return [
        { id: "cloud-auto", title: c.auto, more: [] },
        { id: "cloud-timing", title: c.delay, more: [] },
        { id: "cloud-timing", title: c.keep, more: [] },
        { id: "cloud-manifest", title: c.manifest, more: ["Ludusavi", "PCGamingWiki"] },
        { id: "cloud-account", title: c.account, more: ["Google Drive", c.connect, c.reconnect, c.disconnect] },
      ];
    }
    case "catalog": {
      const c = m.catalog.settings;
      return [
        { id: "catalog-own", title: "FitGirl Repacks", more: [c.refresh, c.ownIntro] },
        { id: "catalog-sources", title: c.title, more: [c.url, c.add] },
        { id: "catalog-suggested", title: c.suggested, more: [c.suggestedHint, c.suggestedShow, "GitHub"] },
        { id: "catalog-bulk", title: c.bulkAdd, more: [c.bulkLabel, c.bulkOnlyFirst] },
      ];
    }
    case "downloads": {
      const d = m.torrent.settings;
      return [
        { id: "download-folder", title: d.folder, more: [] },
        { id: "film-folder", title: d.filmFolder, more: [d.filmTake] },
        { id: "download-seed", title: d.seed, more: ["seed"] },
        { id: "download-limit", title: d.speedLimit, more: [d.download, d.upload] },
      ];
    }
    case "player": {
      const p = m.player.settings;
      return [
        { id: "player", title: p.title, more: [m.player.setup.startOnly, "mpv"] },
        { id: "player-audio", title: p.audio, more: [p.asFile] },
        { id: "player-subtitles", title: p.subtitles, more: [p.off] },
        { id: "player-hdr", title: p.hdr, more: Object.values(p.hdrModes) },
        { id: "player-media-controls", title: p.mediaControls, more: [p.mediaControlsHint] },
      ];
    }
    case "services": {
      const v = s.services;
      const each = [v.startOnBoot, v.remove, v.copyInfo];
      return [
        { id: "hardware-service", title: m.hardware.service, more: [...each, v.pawnio] },
        { id: "dpi-service", title: m.network.dpi.title, more: [...each, v.windivert] },
      ];
    }
    case "dev": {
      const c = m.clawdstage;
      return [
        { id: "clawdstage", title: c.title, more: [c.toggle, c.setup.install, c.pause] },
        { id: "clawdstage-card", title: c.card.title, more: [...Object.values(c.card.parts).map((part) => part.title), c.card.type, c.card.report, c.card.idle, c.card.appId] },
        { id: "clawdstage-buttons", title: c.buttons.title, more: [c.buttons.ours, c.buttons.project, c.buttons.own, "GitHub"] },
        { id: "clawdstage-projects", title: c.projects.title, more: [c.projects.hide] },
        { id: "clawdstage-connection", title: c.connection.title, more: ["hook"] },
        { id: "clawdstage-when", title: c.when.title, more: [c.when.games] },
      ];
    }
    case "system":
      return [
        { id: "update", title: s.update.title, more: [s.update.version, s.update.checkNow, s.update.auto, s.update.notes] },
        { id: "startup", title: s.startup.title, more: [s.startup.label] },
        { id: "window", title: s.window.title, more: [s.window.hideNow] },
        { id: "widget", title: s.widget.title, more: [s.widget.hint] },
        { id: "shortcuts", title: s.shortcuts.title, more: [s.shortcuts.togglePalette, s.shortcuts.paletteAnywhere] },
        { id: "data", title: s.data.folder, more: [] },
        { id: "diagnostics", title: s.diagnostics.title, more: [s.diagnostics.info, s.diagnostics.log, s.diagnostics.preview, s.services.copyInfo] },
        { id: "core", title: s.core.title, more: [s.core.eventBus, s.core.now, s.core.later] },
      ];
  }
}

/** Lower case without accents, so "gorunum" and "GÖRÜNÜM" find "Görünüm". */
const fold = (text: string): string => text.toLowerCase().normalize("NFD").replace(/\p{M}/gu, "").replaceAll("ı", "i");

export interface TabHit {
  tab: SettingsTab;
  settings: ReadonlyArray<Pick<Setting, "id" | "title">>;
}

/** The tabs that match by their own name or by a setting in them, in the menu's order. Every word has to match. */
export function searchSettings(query: string, m: Messages): TabHit[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return [];
  const synonyms: Partial<Record<string, readonly string[]>> = m.settings.search.words;
  const matches = (texts: readonly string[]) => {
    const text = fold(texts.join("\n"));
    return words.every((word) => text.includes(word));
  };
  return TABS.flatMap(({ id: tab }) => {
    const settings = settingsOf(tab, m).filter((x) => matches([x.title, ...x.more, ...(synonyms[x.id] ?? [])]));
    return settings.length > 0 || matches([m.settings.tabs[tab]]) ? [{ tab, settings }] : [];
  });
}
