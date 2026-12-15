import { Plus, RefreshCw, ScanSearch } from "lucide-react";
import { type KeyboardEvent, type ReactNode, useRef } from "react";
import { useAutomation } from "@/app/automation";
import { formatAgo } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { useT } from "@/i18n";
import { cleanableBytes } from "./care";
import { remeasureStorage } from "./folder-store";
import { HUB_TABS, type HubTab, useHub } from "./hub-store";
import { scanSystem, useSystem } from "./system-store";

const ORDER = HUB_TABS;

/**
 * Underline tabs under the page title (Linear / Vercel style): the three
 * sections on the left with their live badges, the current section's
 * actions on the right end of the same strip. Always one line: where the
 * strip is narrow the actions keep only their icon.
 */
export function HubTabs() {
  const m = useT().maintenance;
  const tab = useHub((s) => s.tab);
  const setTab = useHub((s) => s.setTab);
  const refs = useRef<Record<HubTab, HTMLButtonElement | null>>({ storage: null, care: null, automation: null });

  const move = (e: KeyboardEvent, from: HubTab) => {
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (step === 0) return;
    e.preventDefault();
    const next = ORDER[(ORDER.indexOf(from) + step + ORDER.length) % ORDER.length];
    if (next) {
      setTab(next);
      refs.current[next]?.focus();
    }
  };

  return (
    <div className="mt-6 flex items-end justify-between gap-x-4 border-b border-hairline">
      <div role="tablist" aria-label={m.tabsLabel} className="-mb-px flex items-end gap-1">
        {ORDER.map((id) => {
          const active = tab === id;
          return (
            <button
              key={id}
              ref={(el) => {
                refs.current[id] = el;
              }}
              type="button"
              role="tab"
              id={`hub-tab-${id}`}
              aria-selected={active}
              aria-controls="hub-panel"
              tabIndex={active ? 0 : -1}
              onClick={() => setTab(id)}
              onKeyDown={(e) => move(e, id)}
              className={cn(
                "inline-flex h-10 shrink-0 items-center gap-2 border-b-2 px-3 text-[13px] font-medium whitespace-nowrap outline-none transition-colors duration-150 focus-visible:rounded-md focus-visible:ring-2 focus-visible:ring-ring",
                active ? "border-brand text-foreground" : "border-transparent text-muted-foreground hover:text-foreground",
              )}
            >
              {m.tabs[id]}
              <TabBadge id={id} />
            </button>
          );
        })}
      </div>
      <div className="flex h-10 shrink-0 items-center gap-1 pb-1">
        <TabActions tab={tab} />
      </div>
    </div>
  );
}

const BADGE = "numeric inline-flex h-5 items-center rounded-md px-1.5 text-[11px] font-medium";

function TabBadge({ id }: { id: HubTab }) {
  const m = useT().maintenance;
  const caches = useSystem((s) => s.care?.caches);
  const rules = useAutomation((s) => s.rules);
  if (id === "care") {
    const bytes = caches ? cleanableBytes(caches) : 0;
    return bytes > 0 ? <span className={cn(BADGE, "border border-brand-alt/25 bg-brand-alt/[0.07] text-foreground")}>{formatBytes(bytes)}</span> : null;
  }
  if (id === "automation") {
    const active = rules?.filter((r) => r.enabled).length ?? 0;
    return active > 0 ? <span className={cn(BADGE, "border border-hairline bg-elevated text-foreground")}>{m.activeCount(active)}</span> : null;
  }
  return null;
}

function TabActions({ tab }: { tab: HubTab }) {
  const t = useT();
  const m = t.maintenance;
  const measuring = useSystem((s) => s.measuring);
  const scanning = useSystem((s) => s.scanning);
  const scannedAt = useSystem((s) => s.care?.scannedAt ?? null);
  const setRuleDialog = useHub((s) => s.setRuleDialog);

  if (tab === "storage") {
    return (
      <StripAction variant="ghost" disabled={measuring} onClick={remeasureStorage} label={measuring ? m.measuring : m.remeasure}>
        {measuring ? <VantaLoader tone="mono" /> : <RefreshCw aria-hidden />}
      </StripAction>
    );
  }
  if (tab === "care") {
    return (
      <>
        {scannedAt !== null ? (
          <span className="mr-1 hidden text-[12px] whitespace-nowrap text-muted-foreground @4xl:inline">
            {m.lastScan} <span className="numeric text-foreground">{formatAgo(scannedAt)}</span>
          </span>
        ) : null}
        <StripAction variant="ghost" disabled={scanning} onClick={() => void scanSystem()} label={scanning ? m.scanning : m.rescan}>
          {scanning ? <VantaLoader tone="mono" /> : <ScanSearch aria-hidden />}
        </StripAction>
      </>
    );
  }
  return (
    <StripAction variant="secondary" onClick={() => setRuleDialog(true)} label={t.automation.tab.newRule}>
      <Plus aria-hidden />
    </StripAction>
  );
}

/** A button of the strip: icon and label, only the icon (label on hover) where the strip is narrow. */
function StripAction({
  label,
  variant,
  disabled = false,
  onClick,
  children,
}: {
  label: string;
  variant: "ghost" | "secondary";
  disabled?: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <Button size="sm" variant={variant} disabled={disabled} aria-label={label} title={label} onClick={onClick}>
      {children}
      <span className="hidden @3xl:inline">{label}</span>
    </Button>
  );
}
