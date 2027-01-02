import { Suspense, useEffect, useLayoutEffect, useState } from "react";
import { announceMain } from "@/app/arrival";
import { ensureAutomation } from "@/app/automation";
import { ensureCatalog } from "@/app/catalog";
import { ensureClawdstageNotice } from "@/app/clawdstage-update";
import { ensureCloudStatus, loadCloudGames } from "@/app/cloud";
import { useCoverKey } from "@/app/cover-key";
import { ensureCoreStatus } from "@/app/core-status";
import { ensureDeepSleep, replayMissed } from "@/app/deep-sleep";
import { ensureQuitQuestion } from "@/app/quit";
import { ensureSleepCountdown } from "@/app/sleep";
import { ensureLibrary, useLibrary } from "@/app/library";
import { ensurePlayQuiet } from "@/app/play-quiet";
import { ensureMedia } from "@/app/media";
import { ensurePlayer } from "@/app/player";
import type { PageId } from "@/app/navigation";
import { usePageScroll } from "@/app/page-scroll";
import { ensureTorrents, useTorrents } from "@/app/torrents";
import { openedOn, useUiStore } from "@/app/ui-store";
import { ensurePresence, useUninstall } from "@/app/uninstall";
import "@/features/cloud-save/cloudCommands";
import "@/features/catalog/catalogCommands";
import "@/features/game-mode/gameModeCommands";
import { usePaletteHotkeys } from "@/features/command-palette/usePaletteHotkeys";
import "@/features/library/libraryCommands";
import "@/features/maintenance-hub/maintenanceCommands";
import "@/features/media/mediaCommands";
import "@/features/hardware/hardwareCommands";
import "@/features/network/networkCommands";
import { OverviewPage } from "@/features/overview/OverviewPage";
import "@/features/settings/settingsCommands";
import { PlayerSetupHost } from "@/features/player";
import { UpdateQuestion } from "@/features/update";
import { useNotices } from "@/app/notices";
import { NoticeStack } from "@/components/ui/notice-stack";
import { mark } from "@/lib/page-marks";
import { events } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { PageBoundary } from "./Failed";
import { MenuRoom } from "./MenuRoom";
import { QuitHost } from "./QuitHost";
import { Sidebar } from "./Sidebar";
import { SleepHost } from "./SleepHost";
import { TitleBar } from "./TitleBar";
import {
  CatalogPage,
  CloudSavePage,
  CommandPalette,
  ConfirmDialog,
  CoverKeyDialog,
  DownloadsPage,
  HardwarePage,
  LibraryPage,
  MaintenancePage,
  MediaPage,
  NetworkPage,
  SettingsDialog,
  UninstallDialog,
  WARM_UP,
  WatchCatalogPage,
} from "./views";

/** Pages with a grid of covers, where a cover opens a page of its own. */
const GRID_PAGES: readonly PageId[] = ["library", "media", "watch-catalog"];

/** One width for every page; a cover grid widens further, the page of a game or a title keeps the reading width. */
function pageWidth(page: PageId, inDetail: boolean): string {
  if (GRID_PAGES.includes(page)) return inDetail ? "max-w-[1440px]" : "max-w-[1800px]";
  return "max-w-[1600px]";
}

export function MainShell() {
  usePaletteHotkeys();
  const page = useUiStore((s) => s.page);
  const detailId = useUiStore(openedOn);
  const scrollRoot = usePageScroll();

  useLayoutEffect(() => mark("commit"), []);

  useEffect(() => {
    announceMain();
    ensureCoreStatus();
    ensureLibrary();
    void useLibrary.getState().refreshKeyStatus();
    ensurePlayQuiet();
    ensurePresence();
    ensureCatalog();
    ensureTorrents();
    ensurePlayer();
    ensureMedia();
    ensureAutomation();
    ensureSleepCountdown();
    ensureQuitQuestion();
    ensureDeepSleep();
    ensureClawdstageNotice();
    // After the listeners above: what came later they hear themselves.
    void replayMissed();
    ensureCloudStatus(true);
    loadCloudGames();
    // The tray widget's "İndirmeler'i aç".
    let off: (() => void) | undefined;
    let gone = false;
    void events.onNavigate((page) => useUiStore.getState().navigate(page)).then((unlisten) => {
      if (gone) unlisten();
      else off = unlisten;
    });
    // Warm the rest once the shell is idle, one piece per idle moment.
    let id = 0;
    const warm = (next: number) => {
      id = requestIdleCallback(() => {
        void WARM_UP[next]?.preload().finally(() => {
          if (!gone && next + 1 < WARM_UP.length) warm(next + 1);
        });
      });
    };
    warm(0);
    return () => {
      cancelIdleCallback(id);
      gone = true;
      off?.();
    };
  }, []);

  return (
    <div className="paper-ground flex h-full flex-col">
      <TitleBar />
      <MenuRoom>
        <Sidebar />
        {/* It reaches under the menu: a page that glides beside it is not cut off there. Sideways it never scrolls. */}
        <main ref={scrollRoot} data-scroll-root className="relative min-w-0 flex-1 overflow-x-hidden overflow-y-auto pl-(--menu) [scrollbar-gutter:stable]">
          {/* Outside the key: a page still being loaded comes in when it is there, not before. */}
          <Suspense fallback={null}>
            <div
              key={GRID_PAGES.includes(page) ? `${page}-${detailId ?? ""}` : page}
              className={cn(
                "page-in @container relative mx-auto flex min-h-full w-full flex-col px-8 pt-8 pb-12",
                // A page that marks itself `data-fill-viewport` takes exactly the window's height (tall windows only).
                "tall:has-[[data-fill-viewport]]:h-full",
                pageWidth(page, detailId !== null),
              )}
            >
              <PageBoundary page={page}>
                <PageView page={page} />
              </PageBoundary>
            </div>
          </Suspense>
        </main>
      </MenuRoom>
      <SettingsHost />
      <PaletteHost />
      <ConfirmHost />
      <UninstallHost />
      <CoverKeyHost />
      <SleepHost />
      <PlayerSetupHost />
      <QuitHost />
      <UpdateQuestion />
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
    case "media":
      return <MediaPage />;
    case "watch-catalog":
      return <WatchCatalogPage />;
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

/** Here: the suggestion, a game's artwork and Settings open the same window. */
function CoverKeyHost() {
  const open = useCoverKey((s) => s.reason !== null);
  const [mounted, setMounted] = useState(open);
  if (open && !mounted) setMounted(true);

  return mounted ? (
    <Suspense fallback={null}>
      <CoverKeyDialog />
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
