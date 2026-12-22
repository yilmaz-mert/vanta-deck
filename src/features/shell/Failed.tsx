/**
 * What stands in place of something that could not be drawn (the reason goes
 * into the log): a page alone, the menu and the title bar going on; or the
 * whole window, when it happened outside a page (Settings, the palette, the
 * menu, the tray panel).
 */
import { CircleAlert, RotateCw } from "lucide-react";
import type { ReactNode } from "react";
import type { PageId } from "@/app/navigation";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { ErrorBoundary } from "@/components/ui/error-boundary";
import { useT } from "@/i18n";
import { forgetFailedLoads } from "@/lib/kept-load";
import { pageFailure } from "@/lib/page-failure";
import { currentWindowLabel, ipc } from "@/lib/tauri";

function report(page: PageId | null, error: unknown) {
  // Code that could not be loaded is asked for again by the next try.
  forgetFailedLoads();
  ipc.pageFailed(pageFailure(page, error)).catch((err: unknown) => console.error("page failure not logged", err));
}

/** Around one page; mounted anew with every page (the shell's `key`). */
export function PageBoundary({ page, children }: { page: PageId; children: ReactNode }) {
  return (
    <ErrorBoundary onError={(error) => report(page, error)} fallback={(retry) => <PageFailed onRetry={retry} />}>
      {children}
    </ErrorBoundary>
  );
}

/** Around everything a window shows. */
export function WindowBoundary({ children }: { children: ReactNode }) {
  return (
    <ErrorBoundary onError={(error) => report(null, error)} fallback={() => <WindowFailed />}>
      {children}
    </ErrorBoundary>
  );
}

function PageFailed({ onRetry }: { onRetry: () => void }) {
  const t = useT();
  return (
    <EmptyState icon={CircleAlert} art="errorBlot" title={t.shell.failed.page} description={t.shell.failed.pageBody}>
      <Button className="mt-5" onClick={onRetry}>
        <RotateCw />
        {t.common.retry}
      </Button>
    </EmptyState>
  );
}

function WindowFailed() {
  const t = useT().shell.failed;
  return (
    <div role="alert" className="paper-ground flex h-full flex-col">
      {/* The title bar is gone too: the window can still be dragged, and closed from the right-click menu. The tray panel never moves. */}
      {currentWindowLabel() === "tray-widget" ? null : <div data-caption className="h-11 shrink-0" />}
      <EmptyState className="flex-1 border-0 pt-0 pb-16" icon={CircleAlert} art="errorBlot" title={t.window} description={t.windowBody}>
        <Button variant="primary" className="mt-5" onClick={() => window.location.reload()}>
          <RotateCw />
          {t.reload}
        </Button>
      </EmptyState>
    </div>
  );
}
