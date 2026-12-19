import * as DialogPrimitive from "@radix-ui/react-dialog";
import { EyeOff, Keyboard, Search, X } from "lucide-react";
import { type ComponentProps, Fragment, type KeyboardEvent, type ReactNode, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { describeGlobalShortcut, openDataDir, PALETTE_GLOBAL_KEYS, useCoreStatus } from "@/app/core-status";
import { type SettingsTab, useUiStore } from "@/app/ui-store";
import { notify } from "@/app/notices";
import { getT, lower, useT } from "@/i18n";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { PathActions } from "@/components/ui/path-actions";
import { KeyCombo } from "@/components/ui/kbd";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { SlidePill } from "@/components/ui/slide-pill";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { CloudSettingsSection } from "@/features/cloud-save";
import { CatalogSourcesPanel } from "@/features/catalog";
import { HardwareServiceSection } from "@/features/hardware";
import { DpiServiceSection } from "@/features/network";
import { GameModeSection } from "@/features/game-mode";
import { DownloadsSettingsSection } from "@/features/torrent";
import { UpdateSection } from "@/features/update";
import { RADIUS } from "@/lib/radius";
import { errorMessage, ipc, type StartWithWindows } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { AppearanceSection } from "./AppearanceSection";
import { ExternalCaptureSection, IgnoredPathsSection, ScanRootsSection, SteamGridDbSection, StoresSection } from "./LibrarySettings";
import { searchSettings, TABS } from "./settings-index";
import { ControlsSection, CoreSection, DiagnosticsSection } from "./SystemAboutSection";

/**
 * Settings: a window over the page that is open, not a page of its own. The
 * page behind stays mounted and shows a new theme or accent at once. Opened
 * from anywhere with `openSettings(tab)`; going to a page or a game closes it.
 *
 * It starts below the title bar, whose window buttons keep working.
 */
export function SettingsDialog() {
  const open = useUiStore((s) => s.settingsOpen);
  const close = useUiStore((s) => s.closeSettings);
  return (
    <DialogPrimitive.Root open={open} onOpenChange={(on) => (on ? undefined : close())}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="dialog-overlay fixed inset-x-0 top-11 bottom-0 z-50 bg-scrim/60 backdrop-blur-[2px]" />
        <DialogPrimitive.Content
          aria-describedby={undefined}
          onOpenAutoFocus={(e) => {
            e.preventDefault();
            document.getElementById(`settings-tab-${useUiStore.getState().settingsTab}`)?.focus({ preventScroll: true });
          }}
          onInteractOutside={(e) => {
            // The title bar and the notices lie over the page, not outside the window.
            const target = e.detail.originalEvent.target;
            if (target instanceof Element && target.closest("[data-beside-dialog]")) e.preventDefault();
          }}
          className={cn(
            "dialog-content fixed inset-x-0 top-11 bottom-0 z-50 m-auto flex h-[min(720px,calc(100vh-92px))] w-[min(1040px,calc(100vw-48px))] overflow-hidden portrait:h-[min(1080px,calc(100vh-140px))]",
            "rounded-[16px] border border-card-border bg-canvas shadow-[inset_0_1px_0_var(--card-rim),0_24px_60px_-24px_var(--shade)] outline-none",
          )}
        >
          <Frame />
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}

/** The setting to scroll to; a new object each time, so the same one can be asked for again. */
interface Target {
  id: string;
}

function Frame() {
  const tab = useUiStore((s) => s.settingsTab);
  const setTab = useUiStore((s) => s.setSettingsTab);
  // Opened for one setting (`openSettings(tab, setting)`): scroll to it, then and each time it is asked again.
  const focus = useUiStore((s) => s.settingsFocus);
  const [target, setTarget] = useState<Target | null>(focus);
  const [asked, setAsked] = useState(focus);
  if (focus !== asked) {
    setAsked(focus);
    setTarget(focus);
  }
  const m = useT();

  const go = (to: SettingsTab, setting?: string) => {
    setTarget(setting === undefined ? null : { id: setting });
    setTab(to);
  };

  return (
    <>
      <Menu tab={tab} onGo={go} />
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="flex h-14 shrink-0 items-center gap-4 border-b border-hairline pr-3 pl-6">
          <h2 className="min-w-0 flex-1 truncate text-[15px] font-semibold tracking-[-0.01em] text-foreground">{m.settings.tabs[tab]}</h2>
          <DialogPrimitive.Close
            aria-label={m.common.close}
            title={m.common.close}
            className="grid size-8 shrink-0 place-items-center rounded-lg text-muted-foreground outline-none hover:bg-elevated hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
          >
            <X className="size-4" aria-hidden />
          </DialogPrimitive.Close>
        </header>
        <Pane tab={tab} target={target} />
      </div>
    </>
  );
}

const STEPS: Partial<Record<string, number>> = { ArrowUp: -1, ArrowDown: 1 };

/** The fixed left side: the filter, and below it the tabs or what the filter found. */
function Menu({ tab, onGo }: { tab: SettingsTab; onGo: (tab: SettingsTab, setting?: string) => void }) {
  const [query, setQuery] = useState("");
  const list = useRef<HTMLDivElement>(null);
  const group = useId();
  const m = useT();
  const t = m.settings;
  const searching = query.trim() !== "";
  const hits = searching ? searchSettings(query, m) : [];

  /** Moves the keyboard through the list; without a filter the tab follows. */
  const onListKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = STEPS[event.key];
    if (step === undefined) return;
    event.preventDefault();
    const buttons = [...event.currentTarget.querySelectorAll("button")];
    const at = buttons.findIndex((b) => b === document.activeElement);
    const next = (at + step + buttons.length) % buttons.length;
    buttons[next]?.focus();
    const to = searching ? undefined : TABS[next];
    if (to) onGo(to.id);
  };

  const onSearchKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      list.current?.querySelector<HTMLElement>(searching ? "button" : "[aria-selected=true]")?.focus();
    } else if (event.key === "Enter") {
      const first = hits[0];
      if (first) onGo(first.tab, first.settings[0]?.id);
    }
  };

  return (
    <aside className="flex w-[216px] shrink-0 flex-col border-r border-hairline bg-surface">
      <DialogPrimitive.Title className="flex h-14 shrink-0 items-center px-5 text-[15px] font-semibold tracking-[-0.01em] text-foreground">
        {t.title}
      </DialogPrimitive.Title>
      <div className="relative px-3">
        <Search className="pointer-events-none absolute top-1/2 left-5.5 size-3.5 -translate-y-1/2 text-faint" aria-hidden />
        <Input
          type="search"
          aria-label={t.search.label}
          placeholder={t.search.label}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={onSearchKey}
          spellCheck={false}
          autoComplete="off"
          className="h-8 pr-2 pl-8 text-[13px]"
        />
      </div>
      {searching ? (
        <div ref={list} role="group" aria-label={t.search.label} onKeyDown={onListKey} className="flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto p-3">
          {hits.length === 0 ? (
            <p role="status" className="px-2 py-1.5 text-[13px] leading-relaxed text-muted-foreground">
              {t.search.none}
            </p>
          ) : (
            hits.map((hit) => (
              <Fragment key={hit.tab}>
                <TabButton id={hit.tab} pill={tab === hit.tab ? `${group}-hits` : null} onClick={() => onGo(hit.tab)} />
                {hit.settings.map((setting) => (
                  <button
                    key={setting.title}
                    type="button"
                    onClick={() => onGo(hit.tab, setting.id)}
                    className="rounded-lg py-1.5 pr-2 pl-[38px] text-left text-[13px] leading-snug text-muted-foreground outline-none hover:bg-elevated/60 hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
                  >
                    {setting.title}
                  </button>
                ))}
              </Fragment>
            ))
          )}
        </div>
      ) : (
        <div
          ref={list}
          role="tablist"
          aria-orientation="vertical"
          aria-label={t.categories}
          onKeyDown={onListKey}
          className="isolate flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto p-3"
        >
          {TABS.map(({ id }) => (
            <TabButton
              key={id}
              id={id}
              pill={tab === id ? group : null}
              onClick={() => onGo(id)}
              role="tab"
              aria-selected={tab === id}
              aria-controls="settings-panel"
              tabIndex={tab === id ? 0 : -1}
            />
          ))}
        </div>
      )}
    </aside>
  );
}

/** `pill`: the open tab; the group its highlight slides in. */
function TabButton({ id, pill, ...props }: { id: SettingsTab; pill: string | null } & Omit<ComponentProps<"button">, "id">) {
  const label = useT().settings.tabs[id];
  const Icon = TABS.find((t) => t.id === id)?.icon ?? Keyboard;
  return (
    <button
      id={`settings-tab-${id}`}
      type="button"
      className={cn(
        "relative flex h-9 shrink-0 items-center gap-2.5 rounded-lg px-3 text-left text-[13px] outline-none",
        "transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring",
        pill ? "text-foreground" : "text-muted-foreground hover:bg-elevated/60 hover:text-foreground",
      )}
      {...props}
    >
      {pill ? <SlidePill group={pill} value={id} radius={RADIUS.lg} className="bg-elevated" /> : null}
      <Icon className="relative z-10 size-4 shrink-0" strokeWidth={1.75} aria-hidden />
      <span className="relative z-10 min-w-0 truncate">{label}</span>
    </button>
  );
}

/** The only part that scrolls. A new tab starts at its top, a found setting is scrolled to and blinks once. */
function Pane({ tab, target }: { tab: SettingsTab; target: Target | null }) {
  const scroller = useRef<HTMLDivElement>(null);
  const label = useT().settings.tabs[tab];

  useLayoutEffect(() => {
    const box = scroller.current;
    if (!box) return;
    const found = target && box.querySelector<HTMLElement>(`[data-setting="${target.id}"]`);
    if (!found) {
      box.scrollTop = 0;
      return;
    }
    box.scrollTop += found.getBoundingClientRect().top - box.getBoundingClientRect().top - 16;
    if (!window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      found.animate({ opacity: [0.35, 1] }, { duration: 450, easing: "ease-out" });
    }
  }, [tab, target]);

  return (
    <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-6 py-5 [scrollbar-gutter:stable]">
      <div id="settings-panel" role="tabpanel" aria-label={label} className="@container flex min-w-0 flex-col gap-3">
        <TabContent tab={tab} />
      </div>
    </div>
  );
}

function TabContent({ tab }: { tab: SettingsTab }) {
  switch (tab) {
    case "appearance":
      return (
        <>
          <AppearanceSection />
          <InterfaceSection />
        </>
      );
    case "library":
      return (
        <>
          <ExternalCaptureSection />
          <GameModeSection />
          <SteamGridDbSection />
          <StoresSection />
          <ScanRootsSection />
          <IgnoredPathsSection />
        </>
      );
    case "cloud":
      return <CloudSettingsSection />;
    case "catalog":
      return <CatalogSourcesPanel />;
    case "downloads":
      return <DownloadsSettingsSection />;
    case "services":
      return <ServicesTab />;
    case "system":
      return (
        <>
          <ShortcutsSection />
          <ControlsSection />
          <StartupSection />
          <UpdateSection />
          <WindowSection />
          <DataSection />
          <DiagnosticsSection />
          <CoreSection />
        </>
      );
  }
}

/** What runs apart from the app. Their own pages start and stop them. */
function ServicesTab() {
  const t = useT().settings.services;
  return (
    <>
      <p className="max-w-[76ch] px-1 pb-1 text-[13px] leading-relaxed text-muted-foreground">{t.intro}</p>
      <div data-setting="hardware-service" className="flex flex-col gap-3">
        <HardwareServiceSection />
      </div>
      <div data-setting="dpi-service" className="flex flex-col gap-3">
        <DpiServiceSection />
      </div>
    </>
  );
}

function InterfaceSection() {
  const startsCollapsed = useUiStore((s) => s.prefs.sidebarStartsCollapsed);
  const setStartsCollapsed = useUiStore((s) => s.setSidebarStartsCollapsed);
  const brushMenu = useUiStore((s) => s.prefs.brushMenu);
  const setBrushMenu = useUiStore((s) => s.setBrushMenu);
  const t = useT().settings.interface;

  return (
    <Panel data-setting="sidebar">
      <PanelHeader title={t.title} />
      <div className="flex items-center gap-6 px-5 pt-2 pb-5">
        <div className="min-w-0 flex-1">
          <p id="pref-sidebar-title" className="text-[13px] font-medium text-foreground">
            {t.sidebarCollapsed}
          </p>
          <p id="pref-sidebar-desc" className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
            {t.sidebarCollapsedHint}
          </p>
        </div>
        <Switch
          checked={startsCollapsed}
          onCheckedChange={setStartsCollapsed}
          aria-labelledby="pref-sidebar-title"
          aria-describedby="pref-sidebar-desc"
        />
      </div>
      <div data-setting="brush-menu" className="flex items-center gap-6 border-t border-hairline px-5 pt-4 pb-5">
        <div className="min-w-0 flex-1">
          <p id="pref-brush-title" className="text-[13px] font-medium text-foreground">
            {t.brushMenu}
          </p>
          <p id="pref-brush-desc" className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
            {t.brushMenuHint}
          </p>
        </div>
        <Switch checked={brushMenu} onCheckedChange={setBrushMenu} aria-labelledby="pref-brush-title" aria-describedby="pref-brush-desc" />
      </div>
    </Panel>
  );
}

function ShortcutsSection() {
  const snapshot = useCoreStatus((s) => s.snapshot);
  const global = describeGlobalShortcut(snapshot);
  const t = useT().settings.shortcuts;

  const rows: ReadonlyArray<{ keys: readonly string[]; action: string; scope: ReactNode }> = [
    { keys: ["Ctrl", "K"], action: t.togglePalette, scope: t.inApp },
    {
      keys: PALETTE_GLOBAL_KEYS,
      action: t.paletteAnywhere,
      scope: (
        <span className="inline-flex items-center gap-1.5">
          <StatusDot tone={global.tone} />
          {t.systemWide(lower(global.label))}
        </span>
      ),
    },
    { keys: ["Esc"], action: t.closePanel, scope: t.inOpenPanel },
    { keys: ["↑", "↓", "↵"], action: t.navigatePalette, scope: t.inPalette },
  ];

  return (
    <Panel data-setting="shortcuts">
      <PanelHeader title={t.title} />
      <table className="mx-5 mb-3 text-left text-[13px]">
        <thead>
          <tr className="text-[12px] text-faint">
            <th className="py-2 pr-4 font-normal">{t.shortcut}</th>
            <th className="py-2 pr-4 font-normal">{t.action}</th>
            <th className="py-2 font-normal">{t.scope}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.action} className="border-t border-hairline">
              <td className="py-3 pr-4 align-middle">
                <KeyCombo keys={row.keys} />
              </td>
              <td className="py-3 pr-4 text-foreground">{row.action}</td>
              <td className="py-3 text-muted-foreground">{row.scope}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Panel>
  );
}

/** Start with Windows: the truth is the registry, read each time the section opens. */
function StartupSection() {
  const t = useT().settings.startup;
  // `null` until the registry has answered; the switch stays where it is meanwhile.
  const [state, setState] = useState<StartWithWindows | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    ipc
      .startWithWindows()
      .then((now) => live && setState(now))
      .catch((err: unknown) => console.error("start with Windows: read failed", err));
    return () => {
      live = false;
    };
  }, []);

  const change = async (on: boolean) => {
    const before = state;
    setState(on ? "on" : "off");
    setBusy(true);
    try {
      setState(await ipc.setStartWithWindows(on));
    } catch (err) {
      setState(before);
      notify({ tone: "error", title: getT().settings.startup.failed, message: errorMessage(err) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Panel data-setting="startup">
      <PanelHeader title={t.title} />
      <div className="flex items-start gap-4 px-5 pt-2 pb-5">
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-medium text-foreground">{t.label}</p>
          <p className="mt-0.5 max-w-[68ch] text-[12px] leading-relaxed text-muted-foreground">{t.hint}</p>
          {state === "elsewhere" ? <p className="mt-2 max-w-[68ch] text-[12px] leading-relaxed text-foreground">{t.elsewhere}</p> : null}
        </div>
        <Switch
          checked={state === "on"}
          disabled={state === null || busy}
          aria-label={t.label}
          // Hidden until the registry has answered: it does not slide from off to on.
          className={cn("mt-0.5", state === null && "invisible")}
          onCheckedChange={(on) => void change(on)}
        />
      </div>
    </Panel>
  );
}

function WindowSection() {
  const t = useT().settings.window;
  return (
    <Panel data-setting="window">
      <PanelHeader title={t.title} />
      <div className="px-5 pt-2 pb-5">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{t.body}</p>
        <Button
          size="sm"
          className="mt-4"
          onClick={() => {
            ipc.hideMainWindow().catch((err: unknown) => console.error("hide failed", err));
          }}
        >
          <EyeOff />
          {t.hideNow}
        </Button>
      </div>
    </Panel>
  );
}

function DataSection() {
  const snapshot = useCoreStatus((s) => s.snapshot);
  const ready = snapshot.state === "ready" ? snapshot : null;
  const t = useT().settings.data;
  const fallback = snapshot.state === "offline" ? t.desktopOnly : "…";

  return (
    <Panel data-setting="data">
      <PanelHeader title={t.title} />
      <dl className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-8 px-5 pt-2 pb-5">
        <div className="min-w-0">
          <dt className="text-[12px] text-faint">{t.folder}</dt>
          <dd className="numeric mt-1 min-w-0 text-[13px] text-foreground">
            {ready ? <PathActions path={ready.info.dataDir} onOpen={openDataDir} /> : fallback}
          </dd>
        </div>
        <div>
          <dt className="text-[12px] text-faint">{t.version}</dt>
          <dd className="numeric mt-1 text-[13px] text-foreground">{ready ? `v${ready.info.version}` : "—"}</dd>
        </div>
      </dl>
    </Panel>
  );
}
