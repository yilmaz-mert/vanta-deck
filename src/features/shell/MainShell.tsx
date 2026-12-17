import { lazy, Suspense, useEffect, useState } from "react";
import { announceMain } from "@/app/arrival";
import { ensureAutomation } from "@/app/automation";
import { ensureCatalog } from "@/app/catalog";
import { ensureCloudStatus, loadCloudGames } from "@/app/cloud";
import { ensureCoreStatus } from "@/app/core-status";
import { ensureQuitQuestion } from "@/app/quit";
import { ensureSleepCountdown } from "@/app/sleep";
import { ensureLibrary } from "@/app/library";
import type { PageId } from "@/app/navigation";
import { usePageScroll } from "@/app/page-scroll";
import { ensureTorrents, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { ensurePresence, useUninstall } from "@/app/uninstall";
import { CloudSavePage } from "@/features/cloud-save";
import "@/features/cloud-save/cloudCommands";
import "@/features/catalog/catalogCommands";
import { usePaletteHotkeys } from "@/features/command-palette/usePaletteHotkeys";
import "@/features/library/libraryCommands";
import "@/features/maintenance-hub/maintenanceCommands";
import "@/features/hardware/hardwareCommands";
import "@/features/network/networkCommands";
import { OverviewPage } from "@/features/overview/OverviewPage";
import "@/features/settings/settingsCommands";
import { useNotices } from "@/app/notices";
import { NoticeStack } from "@/components/ui/notice-stack";
import { events } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { QuitHost } from "./QuitHost";
import { Sidebar } from "./Sidebar";
import { SleepHost } from "./SleepHost";
import { TitleBar } from "./TitleBar";

const loadPalette = () => import("@/features/command-palette/CommandPalette");
const CommandPalette = lazy(() => loadPalette().then((m) => ({ default: m.CommandPalette })));
const loadSettings = () => import("@/features/settings/SettingsDialog");
const SettingsDialog = lazy(() => loadSettings().then((m) => ({ default: m.SettingsDialog })));
const CatalogPage = lazy(() => import("@/features/catalog/CatalogPage").then((m) => ({ default: m.CatalogPage })));
const DownloadsPage = lazy(() => import("@/features/torrent/DownloadsPage").then((m) => ({ default: m.DownloadsPage })));
const ConfirmDialog = lazy(() => import("@/features/torrent/ConfirmDialog").then((m) => ({ default: m.ConfirmDialog })));
const UninstallDialog = lazy(() => import("@/features/library/UninstallDialog").then((m) => ({ default: m.UninstallDialog })));
const MaintenancePage = lazy(() =>
  import("@/features/maintenance-hub/MaintenancePage").then((m) => ({ default: m.MaintenancePage })),
);
const NetworkPage = lazy(() => import("@/features/network/NetworkPage").then((m) => ({ default: m.NetworkPage })));
const HardwarePage = lazy(() => import("@/features/hardware/HardwarePage").then((m) => ({ default: m.HardwarePage })));
const LibraryPage = lazy(() => import("@/features/library/LibraryPage").then((m) => ({ default: m.LibraryPage })));

/** One width for every page; the cover grid widens further, a game's page keeps the reading width. */
function pageWidth(page: PageId, inDetail: boolean): string {
  if (page === "library") return inDetail ? "max-w-[1440px]" : "max-w-[1800px]";
  return "max-w-[1600px]";
}

export function MainShell() {
  usePaletteHotkeys();
  const page = useUiStore((s) => s.page);
  const detailGameId = useUiStore((s) => s.detailGameId);
  const scrollRoot = usePageScroll();

  useEffect(() => {
    announceMain();
    ensureCoreStatus();
    ensureLibrary();
    ensurePresence();
    ensureCatalog();
    ensureTorrents();
    ensureAutomation();
    ensureSleepCountdown();
    ensureQuitQuestion();
    ensureCloudStatus(true);
    loadCloudGames();
    // The tray widget's "İndirmeler'i aç".
    let off: (() => void) | undefined;
    let gone = false;
    void events.onNavigateToDownloads(() => useUiStore.getState().navigate("downloads")).then((unlisten) => {
      if (gone) unlisten();
      else off = unlisten;
    });
    // Warm both once the shell is idle, so the first Ctrl+K and the first look at Settings are instant.
    const id = requestIdleCallback(() => {
      void loadPalette();
      void loadSettings();
    });
    return () => {
      cancelIdleCallback(id);
      gone = true;
      off?.();
    };
  }, []);

  return (
    <div className="paper-ground flex h-full flex-col">
      <TitleBar />
      <div className="flex min-h-0 flex-1">
        <Sidebar />
        <main ref={scrollRoot} data-scroll-root className="relative min-w-0 flex-1 overflow-y-auto [scrollbar-gutter:stable]">
          {/* Outside the key: a page still being loaded comes in when it is there, not before. */}
          <Suspense fallback={null}>
            <div
              key={page === "library" ? `library-${detailGameId ?? ""}` : page}
              className={cn(
                "page-in @container relative mx-auto flex min-h-full w-full flex-col px-8 pt-8 pb-12",
                // A page that marks itself `data-fill-viewport` takes exactly the window's height (tall windows only).
                "tall:has-[[data-fill-viewport]]:h-full",
                pageWidth(page, detailGameId !== null),
              )}
            >
              <PageView page={page} />
            </div>
          </Suspense>
        </main>
      </div>
      <SettingsHost />
      <PaletteHost />
      <ConfirmHost />
      <UninstallHost />
      <SleepHost />
      <QuitHost />
      <Notices />
    </div>
  );
}

function PageView({ page }: { page: PageId }) {
  switch (page) {
    case "overview":
      return <OverviewPage />;
    case "library":
      return <LibraryPage />;
    case "cloud-save":
      return <CloudSavePage />;
    case "catalog":
      return <CatalogPage />;
    case "downloads":
      return <DownloadsPage />;
    case "maintenance":
      return <MaintenancePage />;
    case "network":
      return <NetworkPage />;
    case "hardware":
      return <HardwarePage />;
  }
}

function Notices() {
  const notices = useNotices((s) => s.notices);
  const dismiss = useNotices((s) => s.dismiss);
  return <NoticeStack notices={notices} onDismiss={dismiss} />;
}

/** Mounts the (lazy) torrent confirmation dialog on the first preview and keeps it afterwards. */
function ConfirmHost() {
  const open = useTorrents((s) => s.confirm !== null);
  const [mounted, setMounted] = useState(open);
  if (open && !mounted) setMounted(true);

  return mounted ? (
    <Suspense fallback={null}>
      <ConfirmDialog />
    </Suspense>
  ) : null;
}

/** Here and not on the game's page or in its table row: both go away with the game. */
function UninstallHost() {
  const open = useUninstall((s) => s.target !== null);
  const [mounted, setMounted] = useState(open);
  if (open && !mounted) setMounted(true);

  return mounted ? (
    <Suspense fallback={null}>
      <UninstallDialog />
    </Suspense>
  ) : null;
}

/** Mounts the (lazy) Settings window on first open and keeps it mounted afterwards. */
function SettingsHost() {
  const open = useUiStore((s) => s.settingsOpen);
  const [mounted, setMounted] = useState(open);
  if (open && !mounted) setMounted(true);

  return mounted ? (
    <Suspense fallback={null}>
      <SettingsDialog />
    </Suspense>
  ) : null;
}

/** Mounts the (lazy) palette on first open and keeps it mounted afterwards. */
function PaletteHost() {
  const open = useUiStore((s) => s.paletteOpen);
  const [mounted, setMounted] = useState(open);
  if (open && !mounted) setMounted(true);

  return mounted ? (
    <Suspense fallback={null}>
      <CommandPalette />
    </Suspense>
  ) : null;
}
