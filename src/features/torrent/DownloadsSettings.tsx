import { Download, FolderInput, Gauge, RotateCcw } from "lucide-react";
import { useEffect, useState } from "react";
import { loadTorrentSettings, updateTorrentSettings, useTorrents } from "@/app/torrents";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Select } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { dialogs } from "@/lib/tauri";

/** Settings tab "İndirmeler": download folder, seeding and speed limits. */
export function DownloadsSettingsSection() {
  const settings = useTorrents((s) => s.settings);

  useEffect(() => loadTorrentSettings(), []);

  const pick = async () => {
    const dir = await dialogs.pickFolder("İndirme klasörünü seç");
    if (dir) await updateTorrentSettings({ downloadDir: dir });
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
              onClick={() => void updateTorrentSettings({ downloadDir: null })}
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
            onCheckedChange={(seed) => void updateTorrentSettings({ seedOnComplete: seed })}
            aria-labelledby="torrent-seed-title"
            aria-describedby="torrent-seed-desc"
          />
        </div>
        <div className="border-t border-hairline pt-4">
          <p className="flex items-center gap-2 text-[13px] font-medium text-foreground">
            <Gauge className="size-4 text-faint" aria-hidden />
            Hız sınırı
          </p>
          <p className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
            Tüm indirmelerin toplamına uygulanır ve çalışırken değişir. Boş ya da 0 = sınırsız.
          </p>
          <div className="mt-3 flex flex-wrap gap-4">
            <LimitField
              id="torrent-down-limit"
              label="İndirme"
              kbps={settings?.downloadLimitKbps ?? null}
              disabled={!settings}
              onSave={(kbps) => updateTorrentSettings({ downloadLimitKbps: kbps })}
            />
            <LimitField
              id="torrent-up-limit"
              label="Gönderme"
              kbps={settings?.uploadLimitKbps ?? null}
              disabled={!settings}
              onSave={(kbps) => updateTorrentSettings({ uploadLimitKbps: kbps })}
            />
          </div>
        </div>
      </div>
    </Panel>
  );
}

type LimitUnit = "KB" | "MB";

/** Largest unit that shows the saved limit exactly. */
function split(kbps: number | null): { amount: string; unit: LimitUnit } {
  if (kbps === null || kbps === 0) return { amount: "", unit: "MB" };
  return kbps % 1024 === 0 ? { amount: String(kbps / 1024), unit: "MB" } : { amount: String(kbps), unit: "KB" };
}

function LimitField({
  id,
  label,
  kbps,
  disabled,
  onSave,
}: {
  id: string;
  label: string;
  kbps: number | null;
  disabled: boolean;
  onSave: (kbps: number | null) => Promise<boolean>;
}) {
  const saved = split(kbps);
  const [amount, setAmount] = useState(saved.amount);
  const [unit, setUnit] = useState<LimitUnit>(saved.unit);

  // A save (or the other settings page) can change the stored value.
  useEffect(() => {
    const next = split(kbps);
    setAmount(next.amount);
    setUnit(next.unit);
  }, [kbps]);

  const parsed = amount.trim() === "" ? 0 : Number(amount);
  const valid = Number.isFinite(parsed) && parsed >= 0;
  const next = valid && parsed > 0 ? Math.round(parsed * (unit === "MB" ? 1024 : 1)) : null;
  const changed = valid && next !== (kbps === 0 ? null : kbps);

  return (
    <form
      className="flex items-end gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        if (changed) void onSave(next);
      }}
    >
      <Field id={id} label={label} error={valid ? null : "Geçerli bir sayı gir."} className="w-[130px]">
        <Input
          id={id}
          type="number"
          inputMode="decimal"
          min={0}
          step="any"
          placeholder="Sınırsız"
          value={amount}
          onChange={(e) => setAmount(e.target.value)}
          disabled={disabled}
          className="numeric"
        />
      </Field>
      <Select
        aria-label={`${label} birimi`}
        value={unit}
        onValueChange={(v) => setUnit(v as LimitUnit)}
        disabled={disabled}
        className="w-[104px]"
        options={[
          { value: "MB", label: "MB/sn" },
          { value: "KB", label: "KB/sn" },
        ]}
      />
      <Button type="submit" size="sm" disabled={disabled || !changed}>
        Uygula
      </Button>
    </form>
  );
}
