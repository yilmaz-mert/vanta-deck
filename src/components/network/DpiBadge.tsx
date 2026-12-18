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
export function DpiBadge({ compact = false, className }: { compact?: boolean; className?: string }) {
  const t = useT().network;
  const status = useServices((s) => s.services?.dpi ?? null);
  if (status === null || status.state === "notInstalled") return null;
  const label = `${t.tabs.dpi}: ${t.states[status.state]}`;
  return (
    <span
      role="img"
      aria-label={label}
      title={label}
      className={cn(
        "inline-flex h-6 shrink-0 items-center gap-2 rounded-md border border-hairline px-2 text-[12px] font-medium whitespace-nowrap text-muted-foreground",
        className,
      )}
    >
      <StatusDot tone={SERVICE_TONES[status.state]} />
      {compact ? "DPI" : label}
    </span>
  );
}
