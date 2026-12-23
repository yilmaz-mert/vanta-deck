import { FolderInput, Gauge, RotateCcw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { loadTorrentSettings, updateTorrentSettings, useTorrents } from "@/app/torrents";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Select } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { useT } from "@/i18n";
import { dialogs } from "@/lib/tauri";

/** Settings tab "İndirmeler": download folder, seeding and speed limits. */
export function DownloadsSettingsSection() {
  const t = useT();
  const s = t.torrent.settings;
  const settings = useTorrents((s) => s.settings);

  useEffect(() => loadTorrentSettings(), []);

  const pick = async () => {
    const dir = await dialogs.pickFolder(t.torrent.disk.pickFolder);
    if (dir) await updateTorrentSettings({ downloadDir: dir });
  };

  return (
    <Panel>
      <PanelHeader title={s.title} />
      <div className="flex flex-col gap-5 px-5 pt-2 pb-5">
        <div data-setting="download-folder">
          <p className="text-[13px] font-medium text-foreground">{s.folder}</p>
          <p className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
            {s.folderHint}
          </p>
          <div className="mt-2 flex flex-wrap items-center gap-2">
            <span className="numeric min-w-0 flex-1 truncate text-[13px] text-foreground select-text" title={settings?.downloadDir}>
              {settings?.downloadDir ?? "…"}
              {settings?.isDefault ? <span className="ml-2 text-faint">{s.isDefault}</span> : null}
            </span>
            <Button size="sm" onClick={() => void pick()} disabled={!settings}>
              <FolderInput />
              {t.common.change}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={!settings || settings.isDefault}
              onClick={() => void updateTorrentSettings({ downloadDir: null })}
            >
              <RotateCcw />
              {s.resetDefault}
            </Button>
          </div>
        </div>
        <div data-setting="download-seed" className="flex items-center gap-6 border-t border-hairline pt-4">
          <div className="min-w-0 flex-1">
            <p id="torrent-seed-title" className="text-[13px] font-medium text-foreground">
              {s.seed}
            </p>
            <p id="torrent-seed-desc" className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
              {s.seedHint}
            </p>
          </div>
          <Switch
            checked={settings?.seedOnComplete ?? false}
            pending={!settings}
            onCheckedChange={(seed) => void updateTorrentSettings({ seedOnComplete: seed })}
            aria-labelledby="torrent-seed-title"
            aria-describedby="torrent-seed-desc"
          />
        </div>
        <div data-setting="download-limit" className="border-t border-hairline pt-4">
          <p className="flex items-center gap-2 text-[13px] font-medium text-foreground">
            <Gauge className="size-4 text-faint" aria-hidden />
            {s.speedLimit}
          </p>
          <p className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
            {s.speedLimitHint}
          </p>
          <div className="mt-3 flex flex-wrap gap-4">
            <LimitField
              id="torrent-down-limit"
              label={s.download}
              kbps={settings?.downloadLimitKbps ?? null}
              disabled={!settings}
              onSave={(kbps) => updateTorrentSettings({ downloadLimitKbps: kbps })}
            />
            <LimitField
              id="torrent-up-limit"
              label={s.upload}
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
  const t = useT();
  const saved = split(kbps);
  const [amount, setAmount] = useState(saved.amount);
  const [unit, setUnit] = useState<LimitUnit>(saved.unit);
  /** Something that is no number: the field gives it out as empty, which would mean "no limit". */
  const [junk, setJunk] = useState(false);

  // A save (or the other settings page) can change the stored value.
  useEffect(() => {
    const next = split(kbps);
    setAmount(next.amount);
    setUnit(next.unit);
  }, [kbps]);

  const parsed = amount.trim() === "" ? 0 : Number(amount);
  const valid = !junk && Number.isFinite(parsed) && parsed >= 0;
  /** As the other settings, without a button: when the field is left, with Enter, and with the unit. */
  const save = (as: LimitUnit = unit) => {
    if (disabled || !valid) return;
    const next = Math.round(parsed * (as === "MB" ? 1024 : 1)) || null;
    if (next !== (kbps || null)) void onSave(next);
  };
  const leave = useRef(save);
  leave.current = save;
  // Closing Settings with the cursor in the field takes it away without a blur.
  useEffect(() => () => leave.current(), []);

  return (
    <div className="flex items-end gap-2">
      <Field id={id} label={label} error={valid ? null : t.torrent.settings.invalidNumber} className="w-[130px]">
        <Input
          id={id}
          type="number"
          inputMode="decimal"
          min={0}
          step="any"
          placeholder={t.torrent.unlimited}
          value={amount}
          onInput={(e) => setJunk(e.currentTarget.validity.badInput)}
          onChange={(e) => setAmount(e.target.value)}
          onBlur={() => save()}
          onKeyDown={(e) => {
            if (e.key === "Enter") save();
          }}
          disabled={disabled}
          className="numeric"
        />
      </Field>
      <Select
        aria-label={t.torrent.settings.unitOf(label)}
        value={unit}
        onValueChange={(v) => {
          setUnit(v as LimitUnit);
          save(v as LimitUnit);
        }}
        disabled={disabled}
        className="w-[104px]"
        options={[
          { value: "MB", label: `MB/${t.common.perSecond}` },
          { value: "KB", label: `KB/${t.common.perSecond}` },
        ]}
      />
    </div>
  );
}
