import { Check, KeyRound, LoaderCircle, PlugZap, Search, ShieldCheck, Trash2 } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { notify } from "@/app/notices";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { errorMessage, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { isConfigured, useIndexer } from "./store";

/**
 * Settings tab "İndirmeler", second panel: the user's own Torznab address and
 * API key. The key goes to Rust once (Credential Manager); only "stored" comes back.
 */
export function IndexerSettingsSection() {
  const settings = useIndexer((s) => s.settings);
  const keyStored = useIndexer((s) => s.keyStored);
  const load = useIndexer((s) => s.load);

  useEffect(() => {
    void load();
  }, [load]);

  const ready = isConfigured(settings, keyStored);

  return (
    <Panel>
      <PanelHeader
        icon={Search}
        title="Torznab indeksleyici"
        aside={
          settings === null ? null : (
            <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
              <StatusDot tone={ready ? "ok" : "idle"} />
              {ready ? "Hazır" : "Kurulmadı"}
            </span>
          )
        }
      />
      <div className="flex flex-col gap-5 px-5 pt-2 pb-5">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">
          İndirmeler sayfasında kendi Prowlarr ya da Jackett kurulumunda arama yapmak için. Vanta Deck hazır bir indeksleyici
          listesi içermez; yalnızca buraya yazdığın adrese bağlanır. Bulunan bir sonuç yine dosya listesi ve klasör onayından
          geçmeden inmez.
        </p>
        <AddressForm />
        <KeyForm />
        <Categories />
      </div>
    </Panel>
  );
}

function AddressForm() {
  const settings = useIndexer((s) => s.settings);
  const saveSettings = useIndexer((s) => s.saveSettings);
  const saved = settings?.baseUrl ?? "";
  const [address, setAddress] = useState(saved);
  const [busy, setBusy] = useState(false);

  useEffect(() => setAddress(saved), [saved]);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!settings) return;
    setBusy(true);
    if (await saveSettings({ ...settings, baseUrl: address.trim() || null })) {
      notify({ tone: "success", title: address.trim() ? "İndeksleyici adresi kaydedildi" : "İndeksleyici adresi kaldırıldı" });
    }
    setBusy(false);
  };

  return (
    <form onSubmit={(e) => void save(e)} className="flex max-w-[640px] flex-wrap items-start gap-2">
      <Field
        id="indexer-address"
        label="Torznab adresi"
        hint="Prowlarr'da indeksleyicinin Torznab bağlantısı (ör. http://localhost:9696/1/), Jackett'te Copy Torznab Feed. http:// yalnızca bu bilgisayar ya da yerel ağ için; anahtar adrese yazılmaz."
        className="min-w-[280px] flex-1"
      >
        <Input
          id="indexer-address"
          value={address}
          onChange={(e) => setAddress(e.target.value)}
          placeholder="http://localhost:9696/1/"
          spellCheck={false}
          autoComplete="off"
          aria-describedby="indexer-address-hint"
          className="numeric"
        />
      </Field>
      <Button type="submit" variant="primary" className="mt-[22px]" disabled={!settings || busy || address.trim() === saved}>
        {busy ? <LoaderCircle className="animate-spin" aria-hidden /> : <Check />}
        {address.trim() === "" && saved !== "" ? "Adresi kaldır" : "Kaydet"}
      </Button>
    </form>
  );
}

function KeyForm() {
  const keyStored = useIndexer((s) => s.keyStored);
  const refreshKey = useIndexer((s) => s.refreshKey);
  const [editing, setEditing] = useState(false);
  const [key, setKey] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const showForm = keyStored === false || editing;

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await ipc.indexer.setKey(key);
      setKey("");
      setEditing(false);
      await refreshKey();
      notify({ tone: "success", title: "İndeksleyici anahtarı kaydedildi" });
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    setBusy(true);
    try {
      await ipc.indexer.deleteKey();
      await refreshKey();
      notify({ tone: "info", title: "İndeksleyici anahtarı silindi" });
    } catch (err) {
      notify({ tone: "error", title: "Anahtar silinemedi", message: errorMessage(err) });
    } finally {
      setBusy(false);
    }
  };

  if (keyStored === null) return null;

  return showForm ? (
    <form onSubmit={(e) => void save(e)} className="flex max-w-[640px] items-start gap-2">
      <Field
        id="indexer-key"
        label="API anahtarı"
        error={error}
        hint="Prowlarr: Settings → General, Jackett: panelin sağ üstü. Windows Kimlik Bilgisi Yöneticisi'nde saklanır."
        className="flex-1"
      >
        <Input
          id="indexer-key"
          type="password"
          autoComplete="off"
          spellCheck={false}
          value={key}
          onChange={(e) => setKey(e.target.value)}
          aria-invalid={error ? true : undefined}
          aria-describedby={error ? "indexer-key-error" : "indexer-key-hint"}
          className="numeric"
        />
      </Field>
      <Button type="submit" variant="primary" className="mt-[22px]" disabled={busy || key.trim() === ""}>
        {busy ? <LoaderCircle className="animate-spin" aria-hidden /> : <ShieldCheck />}
        Kaydet
      </Button>
      {editing ? (
        <Button className="mt-[22px]" onClick={() => setEditing(false)} disabled={busy}>
          Vazgeç
        </Button>
      ) : null}
    </form>
  ) : (
    <div>
      <p className="text-[12px] font-medium text-muted-foreground">API anahtarı</p>
      <div className="mt-1.5 flex flex-wrap items-center gap-3">
        <span
          aria-label="Kayıtlı anahtar gizli"
          className="numeric inline-flex h-9 items-center rounded-lg border border-hairline bg-canvas px-3 text-[13px] tracking-[0.2em] text-muted-foreground"
        >
          <KeyRound className="mr-2 size-3.5 tracking-normal" aria-hidden />
          ••••••••••••••••
        </span>
        <Button onClick={() => setEditing(true)} disabled={busy}>
          Değiştir
        </Button>
        <Button variant="ghost" onClick={() => void remove()} disabled={busy} className="hover:text-destructive">
          <Trash2 />
          Sil
        </Button>
      </div>
    </div>
  );
}

/** "Bağlantıyı dene" and the default search categories it reveals. */
function Categories() {
  const settings = useIndexer((s) => s.settings);
  const keyStored = useIndexer((s) => s.keyStored);
  const caps = useIndexer((s) => s.caps);
  const test = useIndexer((s) => s.test);
  const saveSettings = useIndexer((s) => s.saveSettings);
  const [testing, setTesting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (!settings) return null;
  const ready = isConfigured(settings, keyStored);

  const run = async () => {
    setTesting(true);
    setError(await test());
    setTesting(false);
  };

  const toggle = (id: number) => {
    const categories = settings.categories.includes(id) ? settings.categories.filter((c) => c !== id) : [...settings.categories, id];
    void saveSettings({ ...settings, categories });
  };

  return (
    <div className="flex flex-col gap-3 border-t border-hairline pt-4">
      <div className="flex flex-wrap items-center gap-3">
        <Button onClick={() => void run()} disabled={!ready || testing}>
          {testing ? <LoaderCircle className="animate-spin" aria-hidden /> : <PlugZap />}
          Bağlantıyı dene
        </Button>
        <p role="status" className={cn("min-w-0 text-[13px]", error ? "text-destructive" : "text-muted-foreground")}>
          {!ready
            ? "Önce adresi ve API anahtarını kaydet."
            : error
              ? error
              : caps
                ? `Bağlandı${caps.server ? `: ${caps.server}` : ""}. ${caps.categories.length} kategori.`
                : null}
        </p>
      </div>
      {caps && caps.categories.length > 0 ? (
        <fieldset>
          <legend className="text-[12px] font-medium text-muted-foreground">Varsayılan arama kategorileri</legend>
          <p className="mt-0.5 text-[12px] text-faint">Hiçbiri seçili değilse her kategoride aranır.</p>
          <div className="mt-2 flex flex-wrap gap-1.5">
            {caps.categories.map((c) => {
              const on = settings.categories.includes(c.id);
              return (
                <Button key={c.id} size="sm" variant={on ? "secondary" : "ghost"} aria-pressed={on} onClick={() => toggle(c.id)}>
                  {on ? <Check aria-hidden /> : null}
                  {c.name}
                </Button>
              );
            })}
          </div>
        </fieldset>
      ) : settings.categories.length > 0 ? (
        <p className="text-[12px] text-faint">
          <span className="numeric">{settings.categories.length}</span> varsayılan kategori seçili; değiştirmek için bağlantıyı dene.
        </p>
      ) : null}
    </div>
  );
}
