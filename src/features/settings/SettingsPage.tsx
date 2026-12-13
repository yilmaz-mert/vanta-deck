import { AppWindow, EyeOff, HardDrive, Keyboard, PanelLeft } from "lucide-react";
import type { ReactNode } from "react";
import { describeGlobalShortcut, openDataDir, PALETTE_GLOBAL_KEYS, useCoreStatus } from "@/app/core-status";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { PathActions } from "@/components/ui/path-actions";
import { KeyCombo } from "@/components/ui/kbd";
import { PageHeader } from "@/components/ui/page-header";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { CloudSettingsSection } from "@/features/cloud-save";
import { ipc } from "@/lib/tauri";
import { AppearanceSection } from "./AppearanceSection";
import { ScanRootsSection, SteamGridDbSection } from "./LibrarySettings";

export function SettingsPage() {
  return (
    <>
      <PageHeader title="Ayarlar" description="Arayüz tercihleri, kütüphane kaynakları, bulut yedekleme, kısayollar ve uygulama verisi." />
      <div className="mt-7 flex max-w-[780px] flex-col gap-3">
        <AppearanceSection />
        <InterfaceSection />
        <SteamGridDbSection />
        <ScanRootsSection />
        <CloudSettingsSection />
        <ShortcutsSection />
        <WindowSection />
        <DataSection />
      </div>
    </>
  );
}

function InterfaceSection() {
  const startsCollapsed = useUiStore((s) => s.prefs.sidebarStartsCollapsed);
  const setStartsCollapsed = useUiStore((s) => s.setSidebarStartsCollapsed);

  return (
    <Panel>
      <PanelHeader icon={PanelLeft} title="Arayüz" />
      <div className="flex items-center gap-6 px-5 pt-2 pb-5">
        <div className="min-w-0 flex-1">
          <p id="pref-sidebar-title" className="text-[13px] font-medium text-foreground">
            Sol menü daraltılmış başlasın
          </p>
          <p id="pref-sidebar-desc" className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
            Uygulama açılırken sol menünün durumu. O anki durumu menünün altındaki düğmeyle ya da komut paletinden
            değiştirebilirsin.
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

  const rows: ReadonlyArray<{ keys: readonly string[]; action: string; scope: ReactNode }> = [
    { keys: ["Ctrl", "K"], action: "Komut paletini aç veya kapat", scope: "Uygulama içinde" },
    {
      keys: PALETTE_GLOBAL_KEYS,
      action: "Komut paletini her yerden aç",
      scope: (
        <span className="inline-flex items-center gap-1.5">
          <StatusDot tone={global.tone} />
          Sistem genelinde, {global.label.toLocaleLowerCase("tr")}
        </span>
      ),
    },
    { keys: ["Esc"], action: "Paleti ya da mini widget'ı kapat", scope: "Açık panelde" },
    { keys: ["↑", "↓", "↵"], action: "Palette gezin ve komutu çalıştır", scope: "Komut paletinde" },
  ];

  return (
    <Panel>
      <PanelHeader icon={Keyboard} title="Klavye kısayolları" />
      <table className="mx-5 mb-3 text-left text-[13px]">
        <thead>
          <tr className="text-[12px] text-faint">
            <th className="py-2 pr-4 font-normal">Kısayol</th>
            <th className="py-2 pr-4 font-normal">Eylem</th>
            <th className="py-2 font-normal">Kapsam</th>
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
  return (
    <Panel>
      <PanelHeader icon={AppWindow} title="Pencere davranışı" />
      <div className="px-5 pt-2 pb-5">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">
          Başlık çubuğundaki kapat düğmesi ve Alt+F4 Vanta Deck'i kapatmaz; uygulama sistem tepsisinde çalışmaya devam
          eder. Tamamen çıkmak için tepsi menüsündeki Çıkış'ı ya da komut paletindeki "Vanta Deck'ten çık" komutunu
          kullan.
        </p>
        <Button
          size="sm"
          className="mt-4"
          onClick={() => {
            ipc.hideMainWindow().catch((err: unknown) => console.error("hide failed", err));
          }}
        >
          <EyeOff />
          Şimdi tepsiye gizle
        </Button>
      </div>
    </Panel>
  );
}

function DataSection() {
  const snapshot = useCoreStatus((s) => s.snapshot);
  const ready = snapshot.state === "ready" ? snapshot : null;
  const fallback = snapshot.state === "offline" ? "Masaüstü uygulamasında görünür" : "…";

  return (
    <Panel>
      <PanelHeader icon={HardDrive} title="Uygulama verisi" />
      <dl className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-8 px-5 pt-2 pb-5">
        <div className="min-w-0">
          <dt className="text-[12px] text-faint">Veri klasörü</dt>
          <dd className="numeric mt-1 min-w-0 text-[13px] text-foreground">
            {ready ? <PathActions path={ready.info.dataDir} onOpen={openDataDir} /> : fallback}
          </dd>
        </div>
        <div>
          <dt className="text-[12px] text-faint">Sürüm</dt>
          <dd className="numeric mt-1 text-[13px] text-foreground">{ready ? `v${ready.info.version}` : "—"}</dd>
        </div>
      </dl>
    </Panel>
  );
}
