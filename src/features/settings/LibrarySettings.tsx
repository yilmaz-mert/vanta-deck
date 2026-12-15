import { FolderPlus, FolderSearch, KeyRound, Radar, RefreshCw, ShieldCheck, Trash2 } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import {
  attempt,
  fetchMissingArtwork,
  formatDate,
  hasMissingArtwork,
  pickAndScan,
  requestScan,
  useLibrary,
} from "@/app/library";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { FetchArtworkButton } from "@/features/library";
import { errorMessage, ipc, type LibrarySettings, type ScanRoot } from "@/lib/tauri";

/**
 * SteamGridDB API key. The key goes to Rust once, is validated against
 * SteamGridDB and stored in Windows Credential Manager; the UI only ever
 * learns whether one is stored.
 */
export function SteamGridDbSection() {
  const configured = useLibrary((s) => s.sgdbConfigured);
  const refreshKeyStatus = useLibrary((s) => s.refreshKeyStatus);
  const [editing, setEditing] = useState(false);
  const [key, setKey] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const showForm = configured === false || editing;

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const firstKey = configured === false;
      await ipc.steamGridDb.setKey(key);
      setKey("");
      setEditing(false);
      await refreshKeyStatus();
      notify({ tone: "success", title: "SteamGridDB anahtarı kaydedildi", message: "Eksik ve yeni eklenen oyun görselleri otomatik indirilir." });
      // The first key: fill what is empty right away. Chosen images stay.
      if (firstKey && useLibrary.getState().games.some(hasMissingArtwork)) void fetchMissingArtwork();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    setBusy(true);
    const done = await attempt("Anahtar silinemedi", () => ipc.steamGridDb.deleteKey());
    setBusy(false);
    if (done === null) return;
    await refreshKeyStatus();
    notify({ tone: "info", title: "SteamGridDB anahtarı silindi" });
  };

  return (
    <Panel>
      <PanelHeader
        icon={KeyRound}
        title="SteamGridDB"
        aside={
          configured === null ? null : (
            <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
              <StatusDot tone={configured ? "ok" : "idle"} />
              {configured ? "Anahtar kayıtlı" : "Anahtar yok"}
            </span>
          )
        }
      />
      <div className="px-5 pt-2 pb-5">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">
          Kapak, hero ve logo görselleri için isteğe bağlı. Anahtarı SteamGridDB hesabının Preferences → API sayfasından
          alabilirsin. Anahtar Windows Kimlik Bilgisi Yöneticisi'nde saklanır; uygulama dosyalarına ya da arayüze yazılmaz.
        </p>

        {showForm ? (
          <form onSubmit={(e) => void save(e)} className="mt-4 flex max-w-[560px] items-end gap-2">
            <Field id="sgdb-key" label="API anahtarı" error={error} className="flex-1">
              <Input
                id="sgdb-key"
                type="password"
                autoComplete="off"
                spellCheck={false}
                value={key}
                onChange={(e) => setKey(e.target.value)}
                placeholder="32 karakterlik anahtar"
                aria-invalid={error ? true : undefined}
                aria-describedby={error ? "sgdb-key-error" : undefined}
                className="numeric"
              />
            </Field>
            <Button type="submit" variant="primary" disabled={busy || key.trim() === ""} className={error ? "mb-[22px]" : undefined}>
              {busy ? <VantaLoader tone="mono" /> : <ShieldCheck />}
              Doğrula ve kaydet
            </Button>
            {editing ? (
              <Button onClick={() => setEditing(false)} disabled={busy} className={error ? "mb-[22px]" : undefined}>
                Vazgeç
              </Button>
            ) : null}
          </form>
        ) : configured ? (
          <div className="mt-4 flex flex-wrap items-center gap-3">
            <span
              aria-label="Kayıtlı anahtar gizli"
              className="numeric inline-flex h-9 items-center rounded-lg border border-hairline bg-canvas px-3 text-[13px] tracking-[0.2em] text-muted-foreground"
            >
              ••••••••••••••••
            </span>
            <Button onClick={() => setEditing(true)} disabled={busy}>
              Değiştir
            </Button>
            <Button variant="ghost" onClick={() => void remove()} disabled={busy} className="hover:text-destructive">
              <Trash2 />
              Sil
            </Button>
            <FetchArtworkButton />
          </div>
        ) : null}
      </div>
    </Panel>
  );
}

/**
 * Passive capture: library games started from Steam, Epic or a shortcut are
 * found in the background and tracked like a launch from Vanta Deck
 * (playtime, automation rules, the tray widget, automatic Cloud Save).
 */
export function ExternalCaptureSection() {
  const [settings, setSettings] = useState<LibrarySettings | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    ipc.library
      .settings()
      .then((loaded) => !cancelled && setSettings(loaded))
      .catch(() => !cancelled && setSettings(null));
    return () => {
      cancelled = true;
    };
  }, []);

  const toggle = async (captureExternal: boolean) => {
    if (!settings) return;
    setBusy(true);
    const saved = await attempt("Ayar kaydedilemedi", () => ipc.library.setSettings({ ...settings, captureExternal }));
    setBusy(false);
    if (saved) setSettings(saved);
  };

  return (
    <Panel>
      <PanelHeader icon={Radar} title="Oyun takibi" />
      <div className="flex items-center gap-6 px-5 pt-2 pb-5">
        <div className="min-w-0 flex-1">
          <p id="capture-external-title" className="text-[13px] font-medium text-foreground">
            Harici başlatılan oyunları arka planda yakala (Steam vb.)
          </p>
          <p id="capture-external-desc" className="mt-0.5 max-w-[72ch] text-[13px] leading-relaxed text-muted-foreground">
            Kütüphanendeki bir oyunu Steam'den, Epic'ten ya da masaüstü kısayolundan açtığında Vanta Deck birkaç saniye
            içinde fark eder: oynama süresi, otomasyon kuralları, mini widget ve otomatik Cloud Save aynı şekilde çalışır.
            Steam, tarayıcılar ve çökme raporlayıcıları asla oyun sayılmaz.
          </p>
        </div>
        <Switch
          checked={settings?.captureExternal ?? false}
          disabled={settings === null || busy}
          onCheckedChange={(checked) => void toggle(checked)}
          aria-labelledby="capture-external-title"
          aria-describedby="capture-external-desc"
        />
      </div>
    </Panel>
  );
}

/** Folders scanned before; rescan or forget them. Forgetting never touches the folder. */
export function ScanRootsSection() {
  const [roots, setRoots] = useState<ScanRoot[] | null>(null);
  const [version, setVersion] = useState(0);

  useEffect(() => {
    let cancelled = false;
    ipc.library
      .scanRoots()
      .then((list) => !cancelled && setRoots(list))
      .catch(() => !cancelled && setRoots([]));
    return () => {
      cancelled = true;
    };
  }, [version]);

  const remove = async (root: ScanRoot) => {
    const done = await attempt("Klasör kaldırılamadı", () => ipc.library.removeScanRoot(root.id));
    if (done !== null) setVersion((v) => v + 1);
  };

  return (
    <Panel>
      <PanelHeader
        icon={FolderSearch}
        title="Taranan klasörler"
        aside={
          <Button size="sm" onClick={() => void pickAndScan()}>
            <FolderPlus />
            Klasör ekle
          </Button>
        }
      />
      {roots === null ? null : roots.length === 0 ? (
        <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">
          Henüz klasör taranmadı. Taradığın klasörler burada listelenir; yeni oyun kurduğunda tek tıkla yeniden tarayabilirsin.
        </p>
      ) : (
        <ul className="px-5 pb-2">
          {roots.map((root) => (
            <li key={root.id} className="flex items-center gap-3 border-b border-hairline py-3 last:border-b-0">
              <div className="min-w-0 flex-1">
                <p className="numeric truncate text-[13px] text-foreground select-text" title={root.path}>
                  {root.path}
                </p>
                <p className="mt-0.5 text-[12px] text-faint">
                  Eklendi <span className="numeric">{formatDate(root.addedAt)}</span>
                </p>
              </div>
              <Button size="sm" onClick={() => requestScan(root.path)}>
                <RefreshCw />
                Yeniden tara
              </Button>
              <Button
                size="icon"
                variant="ghost"
                aria-label={`${root.path} listeden kaldır`}
                title="Listeden kaldır (klasöre dokunulmaz)"
                onClick={() => void remove(root)}
              >
                <Trash2 />
              </Button>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}
