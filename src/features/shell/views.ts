/** The shell's pages and dialogs in files of their own, and the order they are loaded in ahead of use. */
import type { PageId } from "@/app/navigation";
import { EditGameDialog, GameDetailView, MoveGameDialog } from "@/features/library/views";
import { TitleDetailView } from "@/features/media/views";
import { EntryDetailView } from "@/features/watch-catalog/views";
import { warmView } from "@/lib/warm-view";

export const CommandPalette = warmView(() => import("@/features/command-palette/CommandPalette").then((m) => m.CommandPalette));
export const SettingsDialog = warmView(() => import("@/features/settings/SettingsDialog").then((m) => m.SettingsDialog));
export const CatalogPage = warmView(() => import("@/features/catalog/CatalogPage").then((m) => m.CatalogPage));
export const DownloadsPage = warmView(() => import("@/features/torrent/DownloadsPage").then((m) => m.DownloadsPage));
export const ConfirmDialog = warmView(() => import("@/features/torrent/ConfirmDialog").then((m) => m.ConfirmDialog));
export const CoverKeyDialog = warmView(() => import("@/features/library/CoverKeyDialog").then((m) => m.CoverKeyDialog));
export const UninstallDialog = warmView(() => import("@/features/library/UninstallDialog").then((m) => m.UninstallDialog));
export const MaintenancePage = warmView(() => import("@/features/maintenance-hub/MaintenancePage").then((m) => m.MaintenancePage));
export const NetworkPage = warmView(() => import("@/features/network/NetworkPage").then((m) => m.NetworkPage));
export const HardwarePage = warmView(() => import("@/features/hardware/HardwarePage").then((m) => m.HardwarePage));
export const LibraryPage = warmView(() => import("@/features/library/LibraryPage").then((m) => m.LibraryPage));
export const MediaPage = warmView(() => import("@/features/media/MediaPage").then((m) => m.MediaPage));
export const WatchCatalogPage = warmView(() => import("@/features/watch-catalog/WatchCatalogPage").then((m) => m.WatchCatalogPage));
export const CloudSavePage = warmView(() => import("@/features/cloud-save/CloudSavePage").then((m) => m.CloudSavePage));

/**
 * Loaded one at a time while the shell is idle, so that a page's first opening
 * draws it at once. The palette and Settings first, the library and a game's
 * page next, the dialogs last. Four rare dialogs (scan preview, adding a game, the
 * picture picker, the opening animation's preview) are not among them.
 */
export const WARM_UP = [
  CommandPalette,
  SettingsDialog,
  LibraryPage,
  GameDetailView,
  DownloadsPage,
  MediaPage,
  TitleDetailView,
  CloudSavePage,
  CatalogPage,
  WatchCatalogPage,
  EntryDetailView,
  MaintenancePage,
  HardwarePage,
  NetworkPage,
  ConfirmDialog,
  UninstallDialog,
  CoverKeyDialog,
  EditGameDialog,
  MoveGameDialog,
];

/** The code of the page that is shown first; the overview is part of the shell. */
export async function loadFirstPage(page: PageId, inDetail: boolean): Promise<void> {
  switch (page) {
    case "overview":
      return;
    case "library":
      await Promise.all([LibraryPage.preload(), inDetail ? GameDetailView.preload() : undefined]);
      return;
    case "media":
      await Promise.all([MediaPage.preload(), inDetail ? TitleDetailView.preload() : undefined]);
      return;
    case "watch-catalog":
      await Promise.all([WatchCatalogPage.preload(), inDetail ? EntryDetailView.preload() : undefined]);
      return;
    case "cloud-save":
      return CloudSavePage.preload();
    case "catalog":
      return CatalogPage.preload();
    case "downloads":
      return DownloadsPage.preload();
    case "maintenance":
      return MaintenancePage.preload();
    case "network":
      return NetworkPage.preload();
    case "hardware":
      return HardwarePage.preload();
  }
}
