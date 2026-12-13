import { lazy, Suspense, useEffect, useState } from "react";
import { ensureCloudStatus, loadCloudGames } from "@/app/cloud";
import { ensureCoreStatus } from "@/app/core-status";
import { ensureFeeds } from "@/app/feeds";
import { ensureLibrary } from "@/app/library";
import { isPlannedPage, type PageId } from "@/app/navigation";
import { ensureTorrents, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { CloudSavePage } from "@/features/cloud-save";
import "@/features/cloud-save/cloudCommands";
import "@/features/feeds/feedsCommands";
import { usePaletteHotkeys } from "@/features/command-palette/usePaletteHotkeys";
import "@/features/library/libraryCommands";
import { OverviewPage } from "@/features/overview/OverviewPage";
import { PlannedModulePage } from "@/features/planned/PlannedModulePage";
import { SettingsPage } from "@/features/settings/SettingsPage";
import { useNotices } from "@/app/notices";
import { NoticeStack } from "@/components/ui/notice-stack";
import { cn } from "@/lib/utils";
import { Sidebar } from "./Sidebar";
import { TitleBar } from "./TitleBar";

const loadPalette = () => import("@/features/command-palette/CommandPalette");
const CommandPalette = lazy(() => loadPalette().then((m) => ({ default: m.CommandPalette })));
const FeedsPage = lazy(() => import("@/features/feeds/FeedsPage").then((m) => ({ default: m.FeedsPage })));
const DownloadsPage = lazy(() => import("@/features/torrent/DownloadsPage").then((m) => ({ default: m.DownloadsPage })));
const ConfirmDialog = lazy(() => import("@/features/torrent/ConfirmDialog").then((m) => ({ default: m.ConfirmDialog })));
const LibraryPage = lazy(() => import("@/features/library/LibraryPage").then((m) => ({ default: m.LibraryPage })));

/** The cover grid fills the window; dashboards widen; forms and prose stay narrow. */
function pageWidth(page: PageId, inDetail: boolean): string {
  switch (page) {
    case "library":
      return inDetail ? "max-w-[1760px]" : "max-w-[2400px]";
    case "overview":
    case "cloud-save":
      return "max-w-[1760px]";
    default:
      return "max-w-[1200px]";
  }
}

export function MainShell() {
  usePaletteHotkeys();
  const page = useUiStore((s) => s.page);
  const inDetail = useUiStore((s) => s.detailGameId !== null);

  useEffect(() => {
    ensureCoreStatus();
    ensureLibrary();
    ensureFeeds();
    ensureTorrents();
    ensureCloudStatus(true);
    loadCloudGames();
    // Warm the palette chunk once the shell is idle so the first Ctrl+K is instant.
    const id = requestIdleCallback(() => void loadPalette());
    return () => cancelIdleCallback(id);
  }, []);

  return (
    <div className="flex h-full flex-col bg-canvas">
      <TitleBar />
      <div className="flex min-h-0 flex-1">
        <Sidebar />
        <main data-scroll-root className="relative min-w-0 flex-1 overflow-y-auto">
          <div aria-hidden className="ambient-top pointer-events-none absolute inset-x-0 top-0 h-80" />
          <div
            className={cn("@container relative mx-auto w-full px-8 pt-8 pb-12", pageWidth(page, inDetail))}
          >
            <Suspense fallback={null}>
              <PageView page={page} />
            </Suspense>
          </div>
        </main>
      </div>
      <PaletteHost />
      <ConfirmHost />
      <Notices />
    </div>
  );
}

function PageView({ page }: { page: PageId }) {
  if (isPlannedPage(page)) return <PlannedModulePage moduleId={page} />;
  switch (page) {
    case "overview":
      return <OverviewPage />;
    case "library":
      return <LibraryPage />;
    case "cloud-save":
      return <CloudSavePage />;
    case "feeds":
      return <FeedsPage />;
    case "downloads":
      return <DownloadsPage />;
    case "settings":
      return <SettingsPage />;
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
