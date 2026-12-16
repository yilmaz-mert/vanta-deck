import { useServices } from "@/app/network-services";
import { StatusDot, type StatusTone } from "@/components/ui/status-dot";
import { useT } from "@/i18n";
import type { ServiceStatus } from "@/lib/tauri";
import { cn } from "@/lib/utils";

export const SERVICE_TONES: Record<ServiceStatus["state"], StatusTone> = {
  notInstalled: "idle",
  stopped: "idle",
  needsElevation: "warn",
  running: "ok",
  error: "warn",
};

/** The DPI engine's state in one line; nothing at all while it is not installed. */
export function DpiBadge({ compact = false, onOpen, className }: { compact?: boolean; onOpen?: () => void; className?: string }) {
  const t = useT().network;
  const status = useServices((s) => s.services?.dpi ?? null);
  if (status === null || status.state === "notInstalled") return null;
  const label = `${t.tabs.dpi}: ${t.states[status.state]}`;
  const look = cn(
    "inline-flex h-6 shrink-0 items-center gap-2 rounded-md border border-hairline px-2 text-[12px] font-medium whitespace-nowrap text-muted-foreground",
    className,
  );
  const content = (
    <>
      <StatusDot tone={SERVICE_TONES[status.state]} />
      {compact ? "DPI" : label}
    </>
  );
  if (onOpen === undefined) {
    return (
      <span role="img" aria-label={label} title={label} className={look}>
        {content}
      </span>
    );
  }
  return (
    <button type="button" onClick={onOpen} className={cn(look, "outline-none transition-colors duration-150 hover:border-hairline-strong hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring")}>
      {content}
    </button>
  );
}
