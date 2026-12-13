import { Download, FolderInput, RotateCcw } from "lucide-react";
import { useEffect, useState } from "react";
import { notify } from "@/app/notices";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Switch } from "@/components/ui/switch";
import { dialogs, errorMessage, ipc, type TorrentSettings, type TorrentSettingsInput } from "@/lib/tauri";

/** Settings tab "İndirmeler": download folder and seeding. */
export function DownloadsSettingsSection() {
  const [settings, setSettings] = useState<TorrentSettings | null>(null);

  useEffect(() => {
    let cancelled = false;
    ipc.torrents
      .settings()
      .then((s) => {
        if (!cancelled) setSettings(s);
      })
      .catch((e: unknown) => notify({ tone: "error", title: "İndirme ayarları okunamadı", message: errorMessage(e) }));
    return () => {
      cancelled = true;
    };
  }, []);

  const save = async (input: TorrentSettingsInput) => {
    try {
      setSettings(await ipc.torrents.setSettings(input));
    } catch (e) {
      notify({ tone: "error", title: "Ayar kaydedilemedi", message: errorMessage(e) });
    }
  };

  const pick = async () => {
    if (!settings) return;
    const dir = await dialogs.pickFolder("İndirme klasörünü seç");
    if (dir) await save({ downloadDir: dir, seedOnComplete: settings.seedOnComplete });
  };

  return (
    <Panel>
      <PanelHeader icon={Download} title="İndirmeler" />
      <div className="flex flex-col gap-5 px-5 pt-2 pb-5">
        <div>
          <p className="text-[13px] font-medium text-foreground">İndirme klasörü</p>
          <p className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
            Her torrent bu klasörde kendi adını taşıyan yeni bir klasöre iner. Sistem klasörleri seçilemez.
          </p>
          <div className="mt-2 flex flex-wrap items-center gap-2">
            <span className="numeric min-w-0 flex-1 truncate text-[13px] text-foreground select-text" title={settings?.downloadDir}>
              {settings?.downloadDir ?? "…"}
              {settings?.isDefault ? <span className="ml-2 text-faint">(varsayılan)</span> : null}
            </span>
            <Button size="sm" onClick={() => void pick()} disabled={!settings}>
              <FolderInput />
              Değiştir
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={!settings || settings.isDefault}
              onClick={() => settings && void save({ downloadDir: null, seedOnComplete: settings.seedOnComplete })}
            >
              <RotateCcw />
              Varsayılana dön
            </Button>
          </div>
        </div>
        <div className="flex items-center gap-6 border-t border-hairline pt-4">
          <div className="min-w-0 flex-1">
            <p id="torrent-seed-title" className="text-[13px] font-medium text-foreground">
              Tamamlanınca paylaşmaya devam et
            </p>
            <p id="torrent-seed-desc" className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
              Kapalıyken biten indirme duraklatılır ve başkalarına gönderilmez. Bir indirmeyi elle sürdürürsen o
              indirme paylaşmaya devam eder.
            </p>
          </div>
          <Switch
            checked={settings?.seedOnComplete ?? false}
            disabled={!settings}
            onCheckedChange={(seed) => settings && void save({ downloadDir: settings.isDefault ? null : settings.downloadDir, seedOnComplete: seed })}
            aria-labelledby="torrent-seed-title"
            aria-describedby="torrent-seed-desc"
          />
        </div>
      </div>
    </Panel>
  );
}
