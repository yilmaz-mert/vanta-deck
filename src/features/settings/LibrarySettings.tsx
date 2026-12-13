import { FolderPlus, FolderSearch, KeyRound, LoaderCircle, RefreshCw, ShieldCheck, Trash2 } from "lucide-react";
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
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { FetchArtworkButton } from "@/features/library";
import { errorMessage, ipc, type ScanRoot } from "@/lib/tauri";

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
  const [offerFetch, setOfferFetch] = useState(false);
  const missing = useLibrary((s) => s.games.filter(hasMissingArtwork).length);
  const showForm = configured === false || editing;

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const firstKey = configured === false;
      await ipc.steamGridDb.setKey(key);
      setOfferFetch(firstKey);
      setKey("");
      setEditing(false);
      await refreshKeyStatus();
      notify({ tone: "success", title: "SteamGridDB anahtarı kaydedildi", message: "Yeni eklenen oyunların görselleri otomatik indirilecek." });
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
              {busy ? <LoaderCircle className="animate-spin" aria-hidden /> : <ShieldCheck />}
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
        {offerFetch && configured && missing > 0 ? (
          <div role="status" className="mt-4 flex flex-wrap items-center gap-3 rounded-xl border border-brand/40 bg-ambient px-4 py-3">
            <p className="min-w-0 flex-1 text-[13px] text-foreground">
              <span className="numeric">{missing}</span> oyunun görseli eksik. Şimdi arka planda indirilsin mi? Seçtiğin görseller
              değiştirilmez.
            </p>
            <Button
              size="sm"
              variant="primary"
              onClick={() => {
                setOfferFetch(false);
                void fetchMissingArtwork();
              }}
            >
              İndir
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setOfferFetch(false)}>
              Sonra
            </Button>
          </div>
        ) : null}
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
