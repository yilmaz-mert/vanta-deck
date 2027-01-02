import { Copy, Minus, Search, Square, X } from "lucide-react";
import { type ReactNode, useRef, useState } from "react";
import { useAtWork } from "@/app/at-work";
import { useUiStore } from "@/app/ui-store";
import { LogoMark } from "@/components/brand/LogoMark";
import { KeyCombo } from "@/components/ui/kbd";
import { GameModeChip } from "@/features/game-mode/GameModeChip";
import { UpdateChip } from "@/features/update";
import { NoticeHistoryChip } from "./NoticeHistory";
import { useT } from "@/i18n";
import { appWindow, ipc } from "@/lib/tauri";
import { useSubscription } from "@/lib/use-subscription";
import { cn } from "@/lib/utils";

/**
 * Frameless window chrome. The header is Windows' own caption (`data-caption`,
 * CSS `app-region: drag` in index.css): dragging, double-click to maximize,
 * right-click for the system menu and dragging to a screen edge come from
 * Windows; buttons are not part of it. It stays usable while Settings is open
 * below it (`data-beside-dialog`).
 */
export function TitleBar() {
  const isMaximized = useIsMaximized();
  const setPaletteOpen = useUiStore((s) => s.setPaletteOpen);
  const t = useT().shell;

  return (
    <header
      data-caption
      data-beside-dialog
      className="pointer-events-auto relative z-20 grid h-11 shrink-0 grid-cols-[1fr_auto_1fr] items-center border-b border-hairline"
    >
      <div className="flex h-full items-center gap-2.5 pl-4">
        <LiveLogo />
        <span className="pointer-events-none text-[13px] font-semibold tracking-[-0.01em] text-foreground">
          Vanta Deck
        </span>
        {/* Left, right after the name: the search box stays in the middle. Only while game mode is on. */}
        <GameModeChip />
      </div>

      <button
        type="button"
        onClick={() => setPaletteOpen(true)}
        aria-label={t.openPalette}
        className={cn(
          "group flex h-8 w-[clamp(260px,34vw,440px)] items-center gap-2.5 rounded-lg border border-hairline-strong bg-segment px-3",
          "text-[13px] text-faint transition-colors duration-150 hover:border-input hover:bg-field hover:text-muted-foreground",
          "outline-none focus-visible:ring-2 focus-visible:ring-ring",
        )}
      >
        <Search className="size-3.5 shrink-0" aria-hidden />
        <span className="truncate">{t.searchHint}</span>
        <KeyCombo keys={["Ctrl", "K"]} className="ml-auto" />
      </button>

      <div className="flex h-full items-center justify-self-end">
      {/* Take room from the empty right side only: the search box stays in the middle. */}
      <NoticeHistoryChip />
      <UpdateChip />
      <nav className="flex h-full" aria-label={t.windowControls}>
        <WindowButton label={t.minimize} onClick={appWindow.minimize}>
          <Minus className="size-4" strokeWidth={1.5} />
        </WindowButton>
        <WindowButton label={isMaximized ? t.restore : t.maximize} onClick={appWindow.toggleMaximize}>
          {isMaximized ? (
            <Copy className="size-3.5 -scale-x-100" strokeWidth={1.5} />
          ) : (
            <Square className="size-3.5" strokeWidth={1.5} />
          )}
        </WindowButton>
        <WindowButton label={t.hideToTray} onClick={ipc.hideMainWindow}>
          <X className="size-4" strokeWidth={1.5} />
        </WindowButton>
      </nav>
      </div>
    </header>
  );
}

function WindowButton({ label, onClick, children }: { label: string; onClick: () => Promise<void>; children: ReactNode }) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={() => {
        onClick().catch((err: unknown) => console.error(`${label} failed`, err));
      }}
      className={cn(
        "grid h-full w-[46px] place-items-center text-muted-foreground transition-colors duration-150",
        "hover:bg-control-hover hover:text-foreground",
        "outline-none focus-visible:bg-control-hover focus-visible:text-foreground focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-ring",
      )}
    >
      {children}
    </button>
  );
}

/** Its dot breathes while a game, a download, an install or a backup runs. */
function LiveLogo() {
  return <LogoMark live={useAtWork()} className="pointer-events-none" />;
}

/** Tracks maximize state; resize events are coalesced to one IPC call per frame. */
function useIsMaximized(): boolean {
  const [isMaximized, setIsMaximized] = useState(false);
  const frame = useRef(0);

  useSubscription(subscribeAndSync, () => {
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      appWindow.isMaximized().then(setIsMaximized, () => {});
    });
  });

  return isMaximized;
}

/** Subscribe to resizes and fire once immediately for the initial state. */
function subscribeAndSync(handler: () => void) {
  handler();
  return appWindow.onResized(handler);
}
