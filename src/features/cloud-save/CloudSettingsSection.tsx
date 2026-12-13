import { CloudUpload, LoaderCircle, LogOut, RefreshCw } from "lucide-react";
import { useState } from "react";
import { formatAgo, useCloud } from "@/app/cloud";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Select } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { type CloudSettings, errorMessage, ipc } from "@/lib/tauri";

const DELAYS: ReadonlyArray<{ secs: number; label: string }> = [
  { secs: 0, label: "Hemen" },
  { secs: 15, label: "15 saniye sonra" },
  { secs: 60, label: "1 dakika sonra" },
  { secs: 300, label: "5 dakika sonra" },
];
const KEEPS: readonly number[] = [3, 5, 10, 20];

/** Settings → Cloud Save: automatic backup, retention, manifest data and the account. */
export function CloudSettingsSection() {
  const status = useCloud((s) => s.status);
  const setStatus = useCloud((s) => s.setStatus);
  const navigate = useUiStore((s) => s.navigate);
  const [saving, setSaving] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [disconnecting, setDisconnecting] = useState(false);

  if (!status) {
    return (
      <Panel>
        <PanelHeader icon={CloudUpload} title="Cloud Save" />
        <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">Bulut yedekleme ayarları henüz okunamadı.</p>
      </Panel>
    );
  }
  const { settings, manifest } = status;

  const update = async (patch: Partial<CloudSettings>) => {
    setSaving(true);
    try {
      setStatus(await ipc.cloud.updateSettings({ ...settings, ...patch }));
    } catch (e) {
      notify({ tone: "error", title: "Ayar kaydedilemedi", message: errorMessage(e) });
    } finally {
      setSaving(false);
    }
  };

  const refreshManifest = async () => {
    setRefreshing(true);
    try {
      const next = await ipc.cloud.refreshManifest();
      setStatus(next);
      notify({ tone: "success", title: "Kayıt konumu verisi güncel", message: `${next.manifest.games.toLocaleString("tr")} oyun tanınıyor.` });
    } catch (e) {
      notify({ tone: "error", title: "Manifest indirilemedi", message: errorMessage(e) });
    } finally {
      setRefreshing(false);
    }
  };

  return (
    <Panel>
      <PanelHeader
        icon={CloudUpload}
        title="Cloud Save"
        aside={
          <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
            <StatusDot tone={status.connected ? "ok" : "idle"} />
            {status.connected ? "Google Drive bağlı" : "Bağlı değil"}
          </span>
        }
      />
      <div className="flex flex-col px-5 pt-2 pb-5">
        <div className="flex items-center gap-6">
          <div className="min-w-0 flex-1">
            <p id="cloud-auto-title" className="text-[13px] font-medium text-foreground">
              Oyun kapanınca otomatik yedekle
            </p>
            <p id="cloud-auto-desc" className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
              Kayıtlar değiştiyse yeni bir sürüm yüklenir. Oyun bazında oyunun detay sayfasından kapatılabilir.
            </p>
          </div>
          <Switch
            checked={settings.autoBackup}
            disabled={saving}
            onCheckedChange={(v) => void update({ autoBackup: v })}
            aria-labelledby="cloud-auto-title"
            aria-describedby="cloud-auto-desc"
          />
        </div>

        <div className="mt-5 grid gap-4 @2xl:grid-cols-2">
          <label className="flex flex-col gap-1.5">
            <span className="text-[12px] text-faint">Yedekleme zamanı</span>
            <Select
              value={settings.backupDelaySecs}
              disabled={saving || !settings.autoBackup}
              onChange={(e) => void update({ backupDelaySecs: Number(e.target.value) })}
            >
              {withCurrent(DELAYS, settings.backupDelaySecs, (secs) => ({ secs, label: `${secs} saniye sonra` })).map((d) => (
                <option key={d.secs} value={d.secs}>
                  {d.label}
                </option>
              ))}
            </Select>
          </label>
          <label className="flex flex-col gap-1.5">
            <span className="text-[12px] text-faint">Oyun başına saklanan sürüm</span>
            <Select value={settings.keepCount} disabled={saving} onChange={(e) => void update({ keepCount: Number(e.target.value) })}>
              {(KEEPS.includes(settings.keepCount) ? KEEPS : [...KEEPS, settings.keepCount].sort((a, b) => a - b)).map((n) => (
                <option key={n} value={n}>
                  {n} sürüm
                </option>
              ))}
            </Select>
          </label>
        </div>
        <p className="mt-2 text-[12px] leading-relaxed text-faint">
          Yeni yedek Drive'da doğrulandıktan sonra en eski sürümler silinir; bir adım başarısız olursa eski yedeklere dokunulmaz.
        </p>

        <div className="mt-5 flex flex-wrap items-center gap-x-6 gap-y-3 border-t border-hairline pt-4">
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium text-foreground">Kayıt konumu verisi</p>
            <p className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">
              {manifest.available ? (
                <>
                  PCGamingWiki/Ludusavi, <span className="numeric">{manifest.games.toLocaleString("tr")}</span> oyun, güncelleme{" "}
                  <span className="numeric">{formatAgo(manifest.fetchedAt)}</span>
                </>
              ) : (
                "Henüz indirilmedi; ilk otomatik bulmada indirilir (yaklaşık 18 MB)."
              )}
            </p>
          </div>
          <Button size="sm" onClick={() => void refreshManifest()} disabled={refreshing}>
            {refreshing ? <LoaderCircle className="animate-spin" aria-hidden /> : <RefreshCw />}
            Şimdi güncelle
          </Button>
        </div>

        <div className="mt-4 flex flex-wrap items-center gap-x-6 gap-y-3 border-t border-hairline pt-4">
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium text-foreground">Google hesabı</p>
            <p className="mt-0.5 truncate text-[13px] text-muted-foreground">
              {status.connected ? (status.accountEmail ?? "Bağlı") : status.clientConfigured ? "Kayıtlı istemci var, bağlı değil" : "Bağlı değil"}
            </p>
          </div>
          {status.connected || status.clientConfigured ? (
            <Button size="sm" onClick={() => setDisconnecting(true)}>
              <LogOut />
              Bağlantıyı kaldır
            </Button>
          ) : (
            <Button size="sm" onClick={() => navigate("cloud-save")}>
              <CloudUpload />
              Bağlan
            </Button>
          )}
        </div>
      </div>
      <DisconnectDialog open={disconnecting} onClose={() => setDisconnecting(false)} />
    </Panel>
  );
}

function withCurrent<T extends { secs: number }>(list: readonly T[], current: number, make: (secs: number) => T): T[] {
  return list.some((d) => d.secs === current) ? [...list] : [...list, make(current)].sort((a, b) => a.secs - b.secs);
}

function DisconnectDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const setStatus = useCloud((s) => s.setStatus);
  const [forget, setForget] = useState(false);
  const [busy, setBusy] = useState(false);

  const disconnect = async () => {
    setBusy(true);
    try {
      setStatus(await ipc.cloud.disconnect(forget));
      notify({ tone: "info", title: "Google Drive bağlantısı kaldırıldı", message: "Drive'daki yedekler yerinde duruyor." });
      onClose();
    } catch (e) {
      notify({ tone: "error", title: "Bağlantı kaldırılamadı", message: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={(next) => !next && !busy && onClose()}>
      <DialogContent
        size="sm"
        title="Google Drive bağlantısı kaldırılsın mı?"
        description="Erişim izni Google'da iptal edilir ve anahtarlar bu bilgisayardan silinir. Drive'daki yedekler silinmez; aynı istemciyle yeniden bağlanınca tekrar bulunur."
      >
        <DialogBody className="pb-1">
          <label className="flex items-start gap-3 rounded-lg border border-hairline bg-canvas px-3 py-2.5">
            <Switch checked={forget} onCheckedChange={setForget} aria-labelledby="cloud-forget-title" className="mt-0.5" />
            <span>
              <span id="cloud-forget-title" className="block text-[13px] text-foreground">
                Client ID ve Secret'ı da sil
              </span>
              <span className="mt-0.5 block text-[12px] leading-relaxed text-muted-foreground">
                Kapalıysa yeniden bağlanırken bilgileri tekrar girmen gerekmez.
              </span>
            </span>
          </label>
        </DialogBody>
        <DialogFooter className="justify-end">
          <Button onClick={onClose} disabled={busy}>
            Vazgeç
          </Button>
          <Button className="border-destructive/40 text-destructive hover:border-destructive/60" disabled={busy} onClick={() => void disconnect()}>
            {busy ? <LoaderCircle className="animate-spin" aria-hidden /> : <LogOut />}
            Bağlantıyı kaldır
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
