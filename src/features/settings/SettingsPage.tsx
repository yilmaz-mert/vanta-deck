import { AppWindow, CloudUpload, Download, EyeOff, Gamepad2, HardDrive, Keyboard, type LucideIcon, Newspaper, Palette, PanelLeft, ServerCog } from "lucide-react";
import type { KeyboardEvent, ReactNode } from "react";
import { describeGlobalShortcut, openDataDir, PALETTE_GLOBAL_KEYS, useCoreStatus } from "@/app/core-status";
import { type SettingsTab, useUiStore } from "@/app/ui-store";
import { lower, useT } from "@/i18n";
import { Button } from "@/components/ui/button";
import { PathActions } from "@/components/ui/path-actions";
import { KeyCombo } from "@/components/ui/kbd";
import { PageHeader } from "@/components/ui/page-header";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { CloudSettingsSection } from "@/features/cloud-save";
import { CatalogSourcesPanel } from "@/features/catalog";
import { HardwareServiceSection } from "@/features/hardware";
import { DpiServiceSection } from "@/features/network";
import { DownloadsSettingsSection } from "@/features/torrent";
import { ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { AppearanceSection } from "./AppearanceSection";
import { ExternalCaptureSection, IgnoredPathsSection, ScanRootsSection, SteamGridDbSection } from "./LibrarySettings";
import { ControlsSection, CoreSection } from "./SystemAboutSection";

const TABS: ReadonlyArray<{ id: SettingsTab; icon: LucideIcon }> = [
  { id: "appearance", icon: Palette },
  { id: "library", icon: Gamepad2 },
  { id: "cloud", icon: CloudUpload },
  { id: "catalog", icon: Newspaper },
  { id: "downloads", icon: Download },
  { id: "services", icon: ServerCog },
  { id: "system", icon: Keyboard },
];

const STEPS: Partial<Record<string, number>> = { ArrowUp: -1, ArrowLeft: -1, ArrowDown: 1, ArrowRight: 1 };

export function SettingsPage() {
  const tab = useUiStore((s) => s.settingsTab);
  const setTab = useUiStore((s) => s.setSettingsTab);
  const t = useT().settings;

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = STEPS[event.key];
    if (step === undefined) return;
    event.preventDefault();
    const at = TABS.findIndex((t) => t.id === tab);
    const next = TABS[(at + step + TABS.length) % TABS.length];
    if (!next) return;
    setTab(next.id);
    document.getElementById(`settings-tab-${next.id}`)?.focus();
  };

  return (
    // A flex item with auto margins shrinks to its content: `w-full` pins every tab to the same 1040 px frame.
    <div className="mx-auto w-full max-w-[1040px] min-w-0">
      <PageHeader title={t.title} description={t.description} />
      <div className="mt-7 grid items-start gap-x-6 gap-y-4 @3xl:grid-cols-[200px_minmax(0,1fr)]">
        <div
          role="tablist"
          aria-label={t.categories}
          onKeyDown={onKeyDown}
          className="flex flex-wrap gap-1 @3xl:sticky @3xl:top-0 @3xl:flex-col"
        >
          {TABS.map(({ id, icon: Icon }) => (
            <button
              key={id}
              id={`settings-tab-${id}`}
              type="button"
              role="tab"
              aria-selected={tab === id}
              aria-controls="settings-panel"
              tabIndex={tab === id ? 0 : -1}
              onClick={() => setTab(id)}
              className={cn(
                "flex h-9 items-center gap-2.5 rounded-lg px-3 text-left text-[13px] whitespace-nowrap outline-none",
                "transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring",
                tab === id ? "bg-elevated text-foreground" : "text-muted-foreground hover:bg-elevated/60 hover:text-foreground",
              )}
            >
              <Icon className="size-4 shrink-0" strokeWidth={1.75} aria-hidden />
              {t.tabs[id]}
            </button>
          ))}
        </div>
        <div id="settings-panel" role="tabpanel" aria-labelledby={`settings-tab-${tab}`} className="flex w-full min-w-0 flex-col gap-3">
          <TabContent tab={tab} />
        </div>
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
          <SteamGridDbSection />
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
          <WindowSection />
          <DataSection />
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
      <HardwareServiceSection />
      <DpiServiceSection />
    </>
  );
}

function InterfaceSection() {
  const startsCollapsed = useUiStore((s) => s.prefs.sidebarStartsCollapsed);
  const setStartsCollapsed = useUiStore((s) => s.setSidebarStartsCollapsed);
  const t = useT().settings.interface;

  return (
    <Panel>
      <PanelHeader icon={PanelLeft} title={t.title} />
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
    <Panel>
      <PanelHeader icon={Keyboard} title={t.title} />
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

function WindowSection() {
  const t = useT().settings.window;
  return (
    <Panel>
      <PanelHeader icon={AppWindow} title={t.title} />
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
    <Panel>
      <PanelHeader icon={HardDrive} title={t.title} />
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
