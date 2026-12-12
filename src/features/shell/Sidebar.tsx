import { motion } from "framer-motion";
import { PanelLeftClose, PanelLeftOpen } from "lucide-react";
import { useCoreStatus } from "@/app/core-status";
import { NAV_GROUPS, type NavItem, SETTINGS_ITEM } from "@/app/navigation";
import { useUiStore } from "@/app/ui-store";
import { cn } from "@/lib/utils";

export function Sidebar() {
  const collapsed = useUiStore((s) => s.sidebarCollapsed);
  const toggleSidebar = useUiStore((s) => s.toggleSidebar);
  const page = useUiStore((s) => s.page);

  return (
    <aside
      className={cn(
        "relative z-10 flex shrink-0 flex-col border-r border-hairline bg-canvas",
        "transition-[width] duration-200 ease-out motion-reduce:transition-none",
        collapsed ? "w-[60px]" : "w-[232px]",
      )}
    >
      <nav aria-label="Ana gezinme" className="flex flex-1 flex-col gap-5 px-2.5 pt-4">
        {NAV_GROUPS.map((group) => (
          <div key={group.phase} role="group" aria-label={`Faz ${group.phase}, ${group.status.toLowerCase()}`}>
            {collapsed ? (
              <div aria-hidden className="mx-2.5 mb-2 h-px bg-hairline" />
            ) : (
              <div aria-hidden className="mb-1.5 flex h-5 items-center justify-between px-2.5 text-[12px]">
                <span className="text-faint">Faz {group.phase}</span>
                {group.status === "Planlı" ? <span className="text-faint/80">Planlı</span> : null}
              </div>
            )}
            <ul className="flex flex-col gap-0.5">
              {group.items.map((item) => (
                <li key={item.id}>
                  <NavButton item={item} active={page === item.id} collapsed={collapsed} planned={group.status === "Planlı"} />
                </li>
              ))}
            </ul>
          </div>
        ))}
      </nav>

      <div className="flex flex-col gap-0.5 border-t border-hairline px-2.5 py-3">
        <NavButton item={SETTINGS_ITEM} active={page === "settings"} collapsed={collapsed} planned={false} />
        <div className={cn("mt-1 flex h-8 items-center", collapsed ? "justify-center" : "justify-between pl-2.5")}>
          {collapsed ? null : <VersionLabel />}
          <button
            type="button"
            onClick={toggleSidebar}
            aria-label={collapsed ? "Sol menüyü genişlet" : "Sol menüyü daralt"}
            aria-expanded={!collapsed}
            title={collapsed ? "Sol menüyü genişlet" : "Sol menüyü daralt"}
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
  item,
  active,
  collapsed,
  planned,
}: {
  item: NavItem;
  active: boolean;
  collapsed: boolean;
  planned: boolean;
}) {
  const navigate = useUiStore((s) => s.navigate);
  const Icon = item.icon;

  return (
    <button
      type="button"
      onClick={() => navigate(item.id)}
      aria-current={active ? "page" : undefined}
      aria-label={collapsed ? item.label : undefined}
      className={cn(
        "group relative flex h-9 w-full items-center gap-3 rounded-lg px-2.5 text-[13px] outline-none",
        "transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring",
        active
          ? "text-foreground"
          : planned
            ? "text-faint hover:bg-elevated/60 hover:text-muted-foreground"
            : "text-muted-foreground hover:bg-elevated/60 hover:text-foreground",
      )}
    >
      {active ? (
        <motion.span
          layoutId="sidebar-active"
          aria-hidden
          className="absolute inset-0 rounded-lg bg-elevated"
          transition={{ type: "spring", stiffness: 520, damping: 42, mass: 0.9 }}
        >
          <span className="absolute -left-2.5 top-2 bottom-2 w-[2px] rounded-r-full bg-brand" />
        </motion.span>
      ) : null}
      <Icon className="relative size-[17px] shrink-0" strokeWidth={1.75} aria-hidden />
      {collapsed ? (
        <span
          aria-hidden
          className={cn(
            "pointer-events-none absolute left-full z-50 ml-3 whitespace-nowrap rounded-md border border-hairline bg-elevated px-2 py-1",
            "text-[12px] text-foreground opacity-0 shadow-lg shadow-black/40 transition-opacity duration-100",
            "group-hover:opacity-100 group-focus-visible:opacity-100",
          )}
        >
          {item.label}
        </span>
      ) : (
        <span className="relative truncate">{item.label}</span>
      )}
    </button>
  );
}

function VersionLabel() {
  const snapshot = useCoreStatus((s) => s.snapshot);
  const label = snapshot.state === "ready" ? `v${snapshot.info.version}` : snapshot.state === "loading" ? "…" : "önizleme";
  return (
    <span className="numeric text-[12px] text-faint" title="Uygulama sürümü">
      {label}
    </span>
  );
}
