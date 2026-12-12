import { lazy, Suspense, useEffect, useState } from "react";
import { ensureCoreStatus } from "@/app/core-status";
import { isPlannedPage, type PageId } from "@/app/navigation";
import { useUiStore } from "@/app/ui-store";
import { CloudSavePage } from "@/features/cloud-save/CloudSavePage";
import { usePaletteHotkeys } from "@/features/command-palette/usePaletteHotkeys";
import { LibraryPage } from "@/features/library/LibraryPage";
import { OverviewPage } from "@/features/overview/OverviewPage";
import { PlannedModulePage } from "@/features/planned/PlannedModulePage";
import { SettingsPage } from "@/features/settings/SettingsPage";
import { Sidebar } from "./Sidebar";
import { TitleBar } from "./TitleBar";

const loadPalette = () => import("@/features/command-palette/CommandPalette");
const CommandPalette = lazy(() => loadPalette().then((m) => ({ default: m.CommandPalette })));

export function MainShell() {
  usePaletteHotkeys();
  const page = useUiStore((s) => s.page);

  useEffect(() => {
    ensureCoreStatus();
    // Warm the palette chunk once the shell is idle so the first Ctrl+K is instant.
    const id = requestIdleCallback(() => void loadPalette());
    return () => cancelIdleCallback(id);
  }, []);

  return (
    <div className="flex h-full flex-col bg-canvas">
      <TitleBar />
      <div className="flex min-h-0 flex-1">
        <Sidebar />
        <main className="relative min-w-0 flex-1 overflow-y-auto">
          <div aria-hidden className="ambient-top pointer-events-none absolute inset-x-0 top-0 h-80" />
          <div className="@container relative mx-auto w-full max-w-[1200px] px-8 pt-8 pb-12">
            <PageView page={page} />
          </div>
        </main>
      </div>
      <PaletteHost />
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
    case "settings":
      return <SettingsPage />;
  }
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
