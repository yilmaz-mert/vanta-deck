import { ArrowDown, type LucideIcon, PackageOpen, PanelLeftClose, PanelLeftOpen, Settings } from "lucide-react";
import { type ComponentProps, type ReactNode, useEffect, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import { inkMask } from "@/components/brand/InkArt";
import { useCoreStatus } from "@/app/core-status";
import { NAV_GROUPS } from "@/app/navigation";
import { useDownloadSummary, useTorrents } from "@/app/torrents";
import { formatPercent, formatSpeed } from "@/lib/format";
import { RADIUS } from "@/lib/radius";
import { isInstalling, type ShownWork, shownWork } from "@/lib/torrent-summary";
import { useUiStore } from "@/app/ui-store";
import { Figure } from "@/components/ui/figure";
import { Drawn } from "@/components/ui/progress-bar";
import { SlidePill } from "@/components/ui/slide-pill";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";

/** Longer than the menu's glide (`MenuRoom`). */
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

  // `MenuRoom` gives the width, and lets the menu and the page glide to a new one together.
  return (
    <aside className="absolute inset-y-0 left-0 z-10 flex w-(--menu) flex-col border-r border-hairline">
      <nav aria-label={t.mainNav} className="flex flex-1 flex-col gap-5 px-2.5 pt-4 short:gap-2.5 short:pt-2">
        {NAV_GROUPS.map((group) => (
          <div key={group.id} role="group" aria-label={group.id === "top" ? undefined : t.groups[group.id]}>
            {/* One height in both states, so the icons below do not jump. */}
            {group.id === "top" ? null : (
              <div aria-hidden className="relative z-10 mb-1.5 flex h-5 items-center justify-between overflow-hidden px-2.5 text-[12px] whitespace-nowrap short:mb-0.5">
                {collapsed ? <span className="h-px w-full bg-hairline" /> : <span className="text-faint">{t.groups[group.id]}</span>}
              </div>
            )}
            <ul className="flex flex-col gap-0.5">
              {group.items.map((item) => {
                const Row = item.id === "downloads" ? DownloadsButton : NavButton;
                return (
                  <li key={item.id}>
                    <Row
                      icon={item.icon}
                      label={t.pages[item.id]}
                      active={page === item.id}
                      group="sidebar"
                      aria-current={page === item.id ? "page" : undefined}
                      onClick={() => navigate(item.id)}
                      collapsed={collapsed}
                      tooltip={tooltips}
                    />
                  </li>
                );
              })}
            </ul>
          </div>
        ))}
      </nav>

      <div className="flex flex-col gap-0.5 border-t border-hairline px-2.5 py-3 short:py-2">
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
        {/* The button keeps to the menu's right edge in both states and travels with it. */}
        <div className="relative mt-1 h-8">
          {collapsed ? null : <VersionLabel />}
          <button
            type="button"
            onClick={toggleSidebar}
            aria-label={collapsed ? t.expandSidebar : t.collapseSidebar}
            aria-expanded={!collapsed}
            title={collapsed ? t.expandSidebar : t.collapseSidebar}
            className="absolute top-0 right-[3px] grid size-8 place-items-center rounded-lg text-faint transition-colors duration-150 hover:bg-control-hover hover:text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            {collapsed ? <PanelLeftOpen className="size-4" aria-hidden /> : <PanelLeftClose className="size-4" aria-hidden />}
          </button>
        </div>
      </div>
    </aside>
  );
}

interface NavButtonProps extends ComponentProps<"button"> {
  icon: LucideIcon;
  label: string;
  active: boolean;
  /** The highlight slides between the items of one group. */
  group: string;
  collapsed: boolean;
  tooltip: boolean;
  /** Lies between the highlight and what is written. */
  underlay?: ReactNode;
  /** More about it, a line each: on hover, and in the tooltip when collapsed. */
  about?: string;
}

// The nav has 10 px (px-2.5) beside it: the ink starts at the window's edge, like the plain pill's 2 px mark.
const BRUSH_BOX = "-left-2.5 -right-1 inset-y-0.5 overflow-hidden";

/**
 * A brush stroke along the row, in the ink of `tone`: the long one, and a short
 * one of its own for the collapsed menu. Each keeps its width while the menu
 * glides, and one fades into the other: ink is never squeezed.
 */
function Stroke({ dry = false, collapsed, tone }: { dry?: boolean; collapsed: boolean; tone: string }) {
  // There or gone: how dark the ink is comes from `tone` and the box around it.
  const layer = (shown: boolean) =>
    cn("absolute inset-y-0 left-0 transition-opacity duration-200 ease-out motion-reduce:transition-none", tone, !shown && "opacity-0");
  return (
    <>
      <span className={cn(layer(!collapsed), "w-[233px]")} style={inkMask(dry ? "strokeDry" : "strokeWet")} />
      <span className={cn(layer(collapsed), "w-[53px]")} style={inkMask(dry ? "strokeDryShort" : "strokeWetShort")} />
    </>
  );
}

function NavButton({ icon: Icon, label, active, group, collapsed, tooltip, underlay = null, about, children, ...props }: NavButtonProps) {
  const brush = useUiStore((s) => s.prefs.brushMenu);
  // The highlight lies outside the button, which would cut it off, and under
  // everything that is written: the buttons and the group names are `z-10`.
  return (
    <div className="group relative">
      {active ? (
        brush ? (
          // "Fırçalı menü": one brush stroke, a little wider than the row; it slides as the pill does.
          <SlidePill group={group} value={label} radius={0} className={BRUSH_BOX}>
            <Stroke collapsed={collapsed} tone="bg-brand/25" />
          </SlidePill>
        ) : (
          <>
            <SlidePill group={group} value={label} radius={RADIUS.lg} className="bg-elevated" />
            <SlidePill group={`${group}-edge`} value={label} radius={1} className="inset-y-2 right-auto -left-2.5 w-[2px] bg-brand" />
          </>
        )
      ) : null}
      {underlay}
      {/* With the brush, the hover is a faint stroke of the same brush: a rounded box would show over the ink. */}
      {brush && !active ? (
        <span
          aria-hidden
          className={cn("pointer-events-none absolute z-[2] opacity-0 transition-opacity duration-150 group-hover:opacity-100", BRUSH_BOX)}
        >
          <Stroke collapsed={collapsed} tone="bg-foreground/[0.08]" />
        </span>
      ) : null}
      <button
        type="button"
        aria-label={collapsed ? [label, about].filter(Boolean).join(", ") : undefined}
        title={collapsed ? undefined : about}
        className={cn(
          "relative z-10 flex h-9 w-full items-center gap-3 overflow-hidden rounded-lg px-2.5 text-[13px] whitespace-nowrap outline-none",
          "transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring",
          active ? "text-foreground" : "text-muted-foreground hover:text-foreground",
          // The usual hover is nearly opaque and would hide the work under it.
          !active && !brush && (underlay ? "hover:bg-highlight" : "hover:bg-elevated/60"),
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
            "text-[12px] whitespace-pre text-foreground opacity-0 shadow-float transition-opacity duration-100",
            "group-hover:opacity-100 group-hover:delay-150 group-has-[:focus-visible]:opacity-100",
          )}
        >
          {label}
          {about ? <span className="numeric mt-0.5 block text-[11px] text-muted-foreground">{about}</span> : null}
        </span>
      ) : null}
    </div>
  );
}

/**
 * "İndirmeler", filling up with what runs: an install, else the downloads
 * (`shownWork`). How far it is stands at the end; names, counts and the speed
 * are in the tooltip, so the label keeps its room. Its own component: only
 * this row is drawn again every second.
 */
function DownloadsButton(props: NavButtonProps) {
  const { active, speed } = useDownloadSummary();
  const installing = useTorrents((s) => (isInstalling(s.install) ? s.install.name : null));
  const work = useTorrents(useShallow((s) => shownWork(s.rows, s.install)));
  const t = useT().shell;
  if (work === null) return <NavButton {...props} />;

  const downloads = work.kind === "download" ? work.ratio : work.beside;
  const about = [
    installing === null ? "" : t.installing(installing),
    active > 0 ? [t.activeDownloads(active), downloads === null ? "" : formatPercent(downloads), formatSpeed(speed)].filter(Boolean).join(" · ") : "",
  ];
  return (
    <NavButton {...props} about={about.filter(Boolean).join("\n")} underlay={<WorkFill key={work.kind} work={work} selected={props.active} collapsed={props.collapsed} />}>
      {props.collapsed ? null : <WorkShare work={work} />}
      {props.collapsed && work.ratio === null ? (
        <span aria-hidden className={cn("absolute top-2 left-[22px] size-2 rounded-full bg-current ring-2 ring-canvas", toneOf(work))} />
      ) : null}
    </NavButton>
  );
}

/** Only work that gains something has its colour; checking and stopping are grey, as on every bar. */
const toneOf = ({ kind, state }: ShownWork) =>
  state !== "normal" ? "text-muted-foreground" : kind === "install" ? "text-work-install" : "text-work-download";

/**
 * "Fırçalı menü": ink drawn by a brush. What is drawn stays where it is and new
 * ink appears at the front: a window opens over a stroke that does not move
 * (the window slides right while the stroke inside slides back by the same
 * amount, on the same timing; transform only). Its front edge is soft, the wet
 * front of the brush. Wet ink for downloads, dry for an install; downloads
 * beside an install are a thin stroke along the bottom, drawn the same way. No
 * rounded clip: the stroke keeps its own brush ends, as the menu stroke does.
 */
function WorkFill({ work, selected, collapsed }: { work: ShownWork; selected: boolean; collapsed: boolean }) {
  const brush = useUiStore((s) => s.prefs.brushMenu);
  if (!brush) return <FlatWorkFill work={work} />;
  return (
    <span aria-hidden className={cn("pointer-events-none absolute inset-y-0 -left-2.5 -right-1 z-[1] overflow-hidden", toneOf(work))}>
      {/* Over the selection stroke the ink is darker (chū, else awai): an install has nearly the brand colour. */}
      {work.ratio === null ? null : (
        <Drawn ratio={work.ratio} className="inset-y-0.5 inset-x-0">
          <span className={cn("absolute inset-0", selected ? "ink-chu" : "ink-awai")}>
            <Stroke dry={work.kind === "install"} collapsed={collapsed} tone="bg-current" />
          </span>
        </Drawn>
      )}
      {work.beside === null ? null : (
        <Drawn ratio={work.beside} className="inset-x-0 bottom-0 h-[3px]">
          <Stroke collapsed={collapsed} tone="bg-work-download" />
        </Drawn>
      )}
    </span>
  );
}

/** "Fırçalı menü" off: a soft fill whose leading edge carries the tone, a thin line for downloads beside an install. */
function FlatWorkFill({ work }: { work: ShownWork }) {
  const slide = (ratio: number) => ({ transform: `translateX(${(ratio - 1) * 100}%)` });
  const SLIDE = "absolute transition-transform duration-500 ease-out motion-reduce:transition-none";
  return (
    <span aria-hidden className={cn("pointer-events-none absolute inset-0 z-[1] overflow-hidden rounded-lg", toneOf(work))}>
      {work.ratio === null ? null : (
        <span className={cn(SLIDE, "work-fill inset-0")} style={slide(work.ratio)}>
          <span className="absolute inset-y-0 right-0 w-[2px] bg-current" />
        </span>
      )}
      {work.beside === null ? null : <span className={cn(SLIDE, "inset-x-0 bottom-0 h-[2px] bg-work-download")} style={slide(work.beside)} />}
    </span>
  );
}

/** Which work it is, and how far. */
function WorkShare({ work }: { work: ShownWork }) {
  const Icon = work.kind === "install" ? PackageOpen : ArrowDown;
  return (
    <span className="numeric ml-auto flex shrink-0 items-center gap-1.5 text-[11px] text-foreground">
      <Icon className={cn("size-3.5", toneOf(work))} aria-hidden />
      {work.ratio === null ? null : <span className="min-w-[5ch] text-right"><Figure>{formatPercent(work.ratio)}</Figure></span>}
    </span>
  );
}

function VersionLabel() {
  const snapshot = useCoreStatus((s) => s.snapshot);
  const t = useT().shell;
  const label = snapshot.state === "ready" ? `v${snapshot.info.version}` : snapshot.state === "loading" ? "…" : t.preview;
  return (
    <span className="numeric absolute top-1/2 right-10 left-2.5 -translate-y-1/2 truncate text-[12px] text-faint" title={t.appVersion}>
      {label}
    </span>
  );
}
