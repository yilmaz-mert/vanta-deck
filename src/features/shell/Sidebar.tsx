import { type LucideIcon, PackageOpen, PanelLeftClose, PanelLeftOpen, Settings } from "lucide-react";
import { type ComponentProps, useEffect, useState } from "react";
import { useCoreStatus } from "@/app/core-status";
import { NAV_GROUPS } from "@/app/navigation";
import { useDownloadSummary, useTorrents } from "@/app/torrents";
import { formatPercent, formatSpeed } from "@/lib/format";
import { RADIUS } from "@/lib/radius";
import { installRatio, isInstalling } from "@/lib/torrent-summary";
import { useUiStore } from "@/app/ui-store";
import { SlidePill } from "@/components/ui/slide-pill";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";

/** Longer than the width transition below. */
const SETTLE_MS = 260;

/** `true` once the sidebar has finished collapsing: only then may tooltips exist. */
function useCollapseSettled(collapsed: boolean): boolean {
  const [settled, setSettled] = useState(collapsed);

  useEffect(() => {
    if (!collapsed) {
      setSettled(false);
      return;
    }
    const timer = setTimeout(() => setSettled(true), SETTLE_MS);
    return () => clearTimeout(timer);
  }, [collapsed]);

  return collapsed && settled;
}

export function Sidebar() {
  const collapsed = useUiStore((s) => s.sidebarCollapsed);
  const toggleSidebar = useUiStore((s) => s.toggleSidebar);
  const page = useUiStore((s) => s.page);
  const navigate = useUiStore((s) => s.navigate);
  const settingsOpen = useUiStore((s) => s.settingsOpen);
  const openSettings = useUiStore((s) => s.openSettings);
  const tooltips = useCollapseSettled(collapsed);
  const m = useT();
  const t = m.shell;

  return (
    <aside
      className={cn(
        "relative z-10 flex shrink-0 flex-col border-r border-hairline",
        "transition-[width] duration-200 ease-out motion-reduce:transition-none",
        collapsed ? "w-[60px]" : "w-[240px]",
      )}
    >
      <nav aria-label={t.mainNav} className="flex flex-1 flex-col gap-5 px-2.5 pt-4">
        {NAV_GROUPS.map((group) => (
          <div key={group.id} role="group" aria-label={group.id === "top" ? undefined : t.groups[group.id]}>
            {/* One height in both states, so the icons below do not jump. */}
            {group.id === "top" ? null : (
              <div aria-hidden className="relative z-10 mb-1.5 flex h-5 items-center justify-between overflow-hidden px-2.5 text-[12px] whitespace-nowrap">
                {collapsed ? <span className="h-px w-full bg-hairline" /> : <span className="text-faint">{t.groups[group.id]}</span>}
              </div>
            )}
            <ul className="flex flex-col gap-0.5">
              {group.items.map((item) => (
                <li key={item.id}>
                  <NavButton
                    icon={item.icon}
                    label={t.pages[item.id]}
                    active={page === item.id}
                    group="sidebar"
                    aria-current={page === item.id ? "page" : undefined}
                    onClick={() => navigate(item.id)}
                    collapsed={collapsed}
                    tooltip={tooltips}
                  >
                    {item.id === "downloads" ? <DownloadsActivity collapsed={collapsed} /> : null}
                  </NavButton>
                </li>
              ))}
            </ul>
          </div>
        ))}
      </nav>

      <div className="flex flex-col gap-0.5 border-t border-hairline px-2.5 py-3">
        <NavButton
          icon={Settings}
          label={m.settings.title}
          active={settingsOpen}
          group="sidebar-settings"
          aria-haspopup="dialog"
          onClick={() => openSettings()}
          collapsed={collapsed}
          tooltip={tooltips}
        />
        <div className={cn("mt-1 flex h-8 items-center", collapsed ? "justify-center" : "justify-between pl-2.5")}>
          {collapsed ? null : <VersionLabel />}
          <button
            type="button"
            onClick={toggleSidebar}
            aria-label={collapsed ? t.expandSidebar : t.collapseSidebar}
            aria-expanded={!collapsed}
            title={collapsed ? t.expandSidebar : t.collapseSidebar}
            className="grid size-8 place-items-center rounded-lg text-faint transition-colors duration-150 hover:bg-elevated hover:text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            {collapsed ? <PanelLeftOpen className="size-4" aria-hidden /> : <PanelLeftClose className="size-4" aria-hidden />}
          </button>
        </div>
      </div>
    </aside>
  );
}

function NavButton({
  icon: Icon,
  label,
  active,
  group,
  collapsed,
  tooltip,
  children,
  ...props
}: {
  icon: LucideIcon;
  label: string;
  active: boolean;
  /** The highlight slides between the items of one group. */
  group: string;
  collapsed: boolean;
  tooltip: boolean;
} & ComponentProps<"button">) {
  // The highlight lies outside the button, which would cut it off, and under
  // everything that is written: the buttons and the group names are `z-10`.
  return (
    <div className="group relative">
      {active ? (
        <>
          <SlidePill group={group} value={label} radius={RADIUS.lg} className="bg-elevated" />
          <SlidePill group={`${group}-edge`} value={label} radius={1} className="inset-y-2 right-auto -left-2.5 w-[2px] bg-brand" />
        </>
      ) : null}
      <button
        type="button"
        aria-label={collapsed ? label : undefined}
        className={cn(
          "relative z-10 flex h-9 w-full items-center gap-3 overflow-hidden rounded-lg px-2.5 text-[13px] whitespace-nowrap outline-none",
          "transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring",
          active ? "text-foreground" : "text-muted-foreground hover:bg-elevated/60 hover:text-foreground",
        )}
        {...props}
      >
        <Icon className="size-[17px] shrink-0" strokeWidth={1.75} aria-hidden />
        {/* Gone as soon as the collapse starts; back once there is room. */}
        <span className={cn("min-w-0 truncate", collapsed ? "opacity-0" : "opacity-100 transition-opacity delay-100 duration-150")}>
          {label}
        </span>
        {children}
      </button>
      {tooltip ? (
        <span
          aria-hidden
          className={cn(
            "pointer-events-none absolute top-1/2 left-full z-50 ml-3 -translate-y-1/2 rounded-md border border-hairline bg-elevated px-2 py-1",
            "text-[12px] whitespace-nowrap text-foreground opacity-0 shadow-lg shadow-black/40 transition-opacity duration-100",
            "group-hover:opacity-100 group-hover:delay-150 group-has-[:focus-visible]:opacity-100",
          )}
        >
          {label}
        </span>
      ) : null}
    </div>
  );
}

/**
 * What the downloads are doing, next to "İndirmeler": the total speed, or how
 * far an install is; the counts and the game are in the tooltip, so the label
 * keeps its room. Only a dot when collapsed.
 */
function DownloadsActivity({ collapsed }: { collapsed: boolean }) {
  const { active, speed } = useDownloadSummary();
  const installing = useTorrents((s) => (isInstalling(s.install) ? s.install.name : null));
  const progress = useTorrents((s) => (isInstalling(s.install) ? installRatio(s.install) : null));
  const t = useT().shell;
  if (active === 0 && installing === null) return null;
  if (collapsed) {
    return <span aria-hidden className="absolute top-2 left-[22px] size-2 rounded-full bg-brand ring-2 ring-canvas" />;
  }
  const about = [active > 0 ? `${t.activeDownloads(active)} · ${t.totalSpeed}` : "", installing === null ? "" : t.installing(installing)].filter(Boolean).join("\n");
  return (
    <span className="numeric ml-auto flex shrink-0 items-center gap-1.5 text-[11px] text-faint" title={about}>
      {installing !== null ? <PackageOpen className="size-3.5 text-brand" aria-label={t.installing(installing)} /> : null}
      {active > 0 ? formatSpeed(speed) : progress !== null ? formatPercent(progress) : null}
    </span>
  );
}

function VersionLabel() {
  const snapshot = useCoreStatus((s) => s.snapshot);
  const t = useT().shell;
  const label = snapshot.state === "ready" ? `v${snapshot.info.version}` : snapshot.state === "loading" ? "…" : t.preview;
  return (
    <span className="numeric min-w-0 truncate text-[12px] text-faint" title={t.appVersion}>
      {label}
    </span>
  );
}
