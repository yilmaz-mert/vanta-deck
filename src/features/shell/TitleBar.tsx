import { Minus, Square, X } from "lucide-react";
import type { ReactNode } from "react";
import { appWindow } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/**
 * Custom title bar for the frameless window. The bar itself is the drag
 * region (double-click toggles maximize); buttons opt out by not carrying
 * the attribute.
 */
export function TitleBar() {
  return (
    <header
      data-tauri-drag-region
      className="relative z-10 flex h-10 shrink-0 items-center justify-between border-b border-hairline bg-canvas/80 backdrop-blur"
    >
      <div data-tauri-drag-region className="flex items-center gap-2.5 pl-4">
        <LogoMark />
        <span data-tauri-drag-region className="text-[13px] font-medium tracking-tight text-muted-foreground">
          Vanta Deck
        </span>
      </div>

      <nav className="flex h-full" aria-label="Pencere kontrolleri">
        <WindowButton label="Küçült" onClick={appWindow.minimize}>
          <Minus className="size-4" strokeWidth={1.5} />
        </WindowButton>
        <WindowButton label="Ekranı kapla" onClick={appWindow.toggleMaximize}>
          <Square className="size-3.5" strokeWidth={1.5} />
        </WindowButton>
        <WindowButton label="Kapat" onClick={appWindow.close} danger>
          <X className="size-4" strokeWidth={1.5} />
        </WindowButton>
      </nav>
    </header>
  );
}

function WindowButton({
  label,
  onClick,
  danger = false,
  children,
}: {
  label: string;
  onClick: () => Promise<void>;
  danger?: boolean;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={() => void onClick()}
      className={cn(
        "grid h-full w-12 place-items-center text-muted-foreground transition-colors duration-150",
        "focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-ring",
        danger ? "hover:bg-[#e81123] hover:text-white" : "hover:bg-elevated hover:text-foreground",
      )}
    >
      {children}
    </button>
  );
}

export function LogoMark({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" aria-hidden className={cn("size-4", className)}>
      <defs>
        <linearGradient id="vd-mark" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stopColor="var(--brand)" />
          <stop offset="1" stopColor="var(--brand-alt)" />
        </linearGradient>
      </defs>
      <path
        d="M5 6 L12 19 L19 6"
        fill="none"
        stroke="url(#vd-mark)"
        strokeWidth={3}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
