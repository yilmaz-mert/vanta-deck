import { lazy, Suspense, useEffect, useLayoutEffect, useState } from "react";
import { announceMain } from "@/app/arrival";
import { ensureAutomation } from "@/app/automation";
import { ensureCatalog } from "@/app/catalog";
import { ensureCloudStatus, loadCloudGames } from "@/app/cloud";
import { ensureCoreStatus } from "@/app/core-status";
import { ensureDeepSleep, replayMissed, wakeUp } from "@/app/deep-sleep";
import { ensureQuitQuestion } from "@/app/quit";
import { ensureSleepCountdown } from "@/app/sleep";
import { ensureLibrary } from "@/app/library";
import { ensurePlayQuiet } from "@/app/play-quiet";
import type { PageId } from "@/app/navigation";
import { usePageScroll } from "@/app/page-scroll";
import { ensureTorrents, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { ensurePresence, useUninstall } from "@/app/uninstall";
import "@/features/cloud-save/cloudCommands";
import "@/features/catalog/catalogCommands";
import "@/features/game-mode/gameModeCommands";
import { usePaletteHotkeys } from "@/features/command-palette/usePaletteHotkeys";
import "@/features/library/libraryCommands";
import "@/features/maintenance-hub/maintenanceCommands";
import "@/features/hardware/hardwareCommands";
import "@/features/network/networkCommands";
import { OverviewPage } from "@/features/overview/OverviewPage";
import "@/features/settings/settingsCommands";
import { UpdateQuestion } from "@/features/update";
import { useNotices } from "@/app/notices";
import { NoticeStack } from "@/components/ui/notice-stack";
import { mark } from "@/lib/page-marks";
import { events } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { PageBoundary } from "./Failed";
import { QuitHost } from "./QuitHost";
import { Sidebar } from "./Sidebar";
import { SleepHost } from "./SleepHost";
import { TitleBar } from "./TitleBar";

const loadPalette = () => import("@/features/command-palette/CommandPalette");
const CommandPalette = lazy(() => loadPalette().then((m) => ({ default: m.CommandPalette })));
const loadSettings = () => import("@/features/settings/SettingsDialog");
const SettingsDialog = lazy(() => loadSettings().then((m) => ({ default: m.SettingsDialog })));
const loadCatalog = () => import("@/features/catalog/CatalogPage");
const CatalogPage = lazy(() => loadCatalog().then((m) => ({ default: m.CatalogPage })));
const loadDownloads = () => import("@/features/torrent/DownloadsPage");
const DownloadsPage = lazy(() => loadDownloads().then((m) => ({ default: m.DownloadsPage })));
const ConfirmDialog = lazy(() => import("@/features/torrent/ConfirmDialog").then((m) => ({ default: m.ConfirmDialog })));
const UninstallDialog = lazy(() => import("@/features/library/UninstallDialog").then((m) => ({ default: m.UninstallDialog })));
const loadMaintenance = () => import("@/features/maintenance-hub/MaintenancePage");
const MaintenancePage = lazy(() => loadMaintenance().then((m) => ({ default: m.MaintenancePage })));
const loadNetwork = () => import("@/features/network/NetworkPage");
const NetworkPage = lazy(() => loadNetwork().then((m) => ({ default: m.NetworkPage })));
const loadHardware = () => import("@/features/hardware/HardwarePage");
const HardwarePage = lazy(() => loadHardware().then((m) => ({ default: m.HardwarePage })));
const loadLibrary = () => import("@/features/library/LibraryPage");
const LibraryPage = lazy(() => loadLibrary().then((m) => ({ default: m.LibraryPage })));
const loadCloudSave = () => import("@/features/cloud-save/CloudSavePage");
const CloudSavePage = lazy(() => loadCloudSave().then((m) => ({ default: m.CloudSavePage })));

/**
 * Loaded one at a time while the shell is idle: a page opened for the first
 * time would otherwise leave the main area empty for a frame or two (the
 * `Suspense` fallback), and the page state lives in zustand, whose updates a
 * transition cannot hold back. The palette and Settings first, the library next.
 */
// A window built after deep sleep opens where the one before was, before its first render.
wakeUp();

const WARM_UP = [loadPalette, loadSettings, loadLibrary, loadDownloads, loadCloudSave, loadCatalog, loadMaintenance, loadHardware, loadNetwork];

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

  useLayoutEffect(() => mark("commit"), []);

  useEffect(() => {
    announceMain();
    ensureCoreStatus();
    ensureLibrary();
    ensurePlayQuiet();
    ensurePresence();
    ensureCatalog();
    ensureTorrents();
    ensureAutomation();
    ensureSleepCountdown();
    ensureQuitQuestion();
    ensureDeepSleep();
    // After the listeners above: what came later they hear themselves.
    void replayMissed();
    ensureCloudStatus(true);
    loadCloudGames();
    // The tray widget's "İndirmeler'i aç".
    let off: (() => void) | undefined;
    let gone = false;
    void events.onNavigateToDownloads(() => useUiStore.getState().navigate("downloads")).then((unlisten) => {
      if (gone) unlisten();
      else off = unlisten;
    });
    // Warm the rest once the shell is idle, one piece per idle moment.
    let id = 0;
    const warm = (next: number) => {
      id = requestIdleCallback(() => {
        void WARM_UP[next]?.().finally(() => {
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
              <PageBoundary page={page}>
                <PageView page={page} />
              </PageBoundary>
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
