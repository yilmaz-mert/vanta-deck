import { Pencil, Plus, Rss, Trash2, X } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { formatAgo } from "@/app/cloud";
import { useFeeds } from "@/app/feeds";
import { notify } from "@/app/notices";
import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { errorMessage, type Feed, type FeedSettings, ipc } from "@/lib/tauri";

const TEMPLATE_HINT = "İsteğe bağlı: kaynağın kendi sitesinde arama. https:// ile başlar, {query} içerir, kaynakla aynı alan adında olur.";
const TEMPLATE_PLACEHOLDER = "https://ornek.com/?s={query}&feed=rss2";

const INTERVALS: ReadonlyArray<{ mins: number; label: string }> = [
  { mins: 15, label: "15 dakikada bir" },
  { mins: 30, label: "30 dakikada bir" },
  { mins: 60, label: "Saatte bir" },
  { mins: 360, label: "6 saatte bir" },
  { mins: 0, label: "Yalnızca ben yenileyince" },
];

/** Settings tab "Haber Akışı": sources, refresh interval and keywords. */
export function FeedsSettingsSection() {
  return (
    <>
      <SourcesPanel />
      <PreferencesPanel />
    </>
  );
}

function SourcesPanel() {
  const feeds = useFeeds((s) => s.feeds);
  const [url, setUrl] = useState("");
  const [template, setTemplate] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);

  const add = async (e: FormEvent) => {
    e.preventDefault();
    if (adding || url.trim() === "") return;
    setAdding(true);
    setError(null);
    try {
      const feed = await ipc.feeds.add(url.trim(), template.trim() === "" ? null : template.trim());
      setUrl("");
      setTemplate("");
      notify({ tone: "success", title: `${feed.title} eklendi`, message: `${feed.itemCount} haber okundu.` });
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setAdding(false);
    }
  };

  const remove = (id: number, title: string) => {
    ipc.feeds.remove(id).catch((err: unknown) => notify({ tone: "error", title: `${title} kaldırılamadı`, message: errorMessage(err) }));
  };

  return (
    <Panel>
      <PanelHeader icon={Rss} title="Haber kaynakları" />
      <form onSubmit={(e) => void add(e)} className="flex flex-col gap-3 px-5 pt-2">
        <Field id="feed-url" label="RSS / Atom / JSON Feed adresi" error={error} hint="Yalnızca https:// adresleri; yerel ağ adresleri reddedilir.">
          <Input
            id="feed-url"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            placeholder="https://ornek.com/feed.xml"
            inputMode="url"
            aria-describedby={error ? "feed-url-error" : "feed-url-hint"}
            disabled={adding}
          />
        </Field>
        <Field id="feed-search" label="Arama adresi" hint={TEMPLATE_HINT}>
          <Input
            id="feed-search"
            value={template}
            onChange={(e) => setTemplate(e.target.value)}
            placeholder={TEMPLATE_PLACEHOLDER}
            inputMode="url"
            aria-describedby="feed-search-hint"
            disabled={adding}
          />
        </Field>
        <div>
          <Button type="submit" variant="primary" disabled={adding || url.trim() === ""}>
            <Plus />
            {adding ? "Ekleniyor…" : "Ekle"}
          </Button>
        </div>
      </form>
      <ul className="mt-4 flex flex-col px-5 pb-4">
        {feeds === null ? (
          <li className="py-3 text-[13px] text-muted-foreground">Yükleniyor…</li>
        ) : feeds.length === 0 ? (
          <li className="py-3 text-[13px] text-muted-foreground">Henüz kaynak eklenmedi.</li>
        ) : (
          feeds.map((f) => (
            <li key={f.id} className="flex items-center gap-3 border-t border-hairline py-3">
              <div className="min-w-0 flex-1">
                <p className="truncate text-[13px] font-medium text-foreground">{f.title}</p>
                <p className="numeric truncate text-[12px] text-faint" title={f.url}>
                  {f.url}
                </p>
                {f.lastError ? (
                  <p role="alert" className="mt-0.5 text-[12px] text-destructive">
                    Son yenileme başarısız: {f.lastError}
                  </p>
                ) : (
                  <p className="mt-0.5 text-[12px] text-muted-foreground">
                    <span className="numeric">{f.itemCount}</span> haber · {f.lastFetchedAt === null ? "henüz yenilenmedi" : `${formatAgo(f.lastFetchedAt)} yenilendi`}
                  </p>
                )}
                <SearchTemplateEditor feed={f} />
              </div>
              <Button size="icon" variant="ghost" aria-label={`${f.title} kaynağını kaldır`} title="Kaynağı kaldır" className="hover:text-destructive" onClick={() => remove(f.id, f.title)}>
                <Trash2 />
              </Button>
            </li>
          ))
        )}
      </ul>
    </Panel>
  );
}

/** The source's own-site search address: shown, edited and cleared here. */
function SearchTemplateEditor({ feed }: { feed: Feed }) {
  const [editing, setEditing] = useState(false);
  const [value, setValue] = useState(feed.searchUrlTemplate ?? "");
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (saving) return;
    setSaving(true);
    setError(null);
    try {
      await ipc.feeds.setSearchTemplate(feed.id, value.trim());
      setEditing(false);
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  if (!editing) {
    return (
      <p className="mt-1 flex items-center gap-1.5 text-[12px] text-muted-foreground">
        <span className="min-w-0 truncate" title={feed.searchUrlTemplate ?? undefined}>
          {feed.searchUrlTemplate ? `Arama: ${feed.searchUrlTemplate}` : "Kaynakta arama kapalı"}
        </span>
        <button
          type="button"
          aria-label={`${feed.title} arama adresini düzenle`}
          title="Arama adresini düzenle"
          onClick={() => {
            setValue(feed.searchUrlTemplate ?? "");
            setEditing(true);
          }}
          className="shrink-0 rounded p-1 text-faint outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
        >
          <Pencil className="size-3.5" aria-hidden />
        </button>
      </p>
    );
  }
  return (
    <form onSubmit={(e) => void save(e)} className="mt-2 flex flex-col gap-2">
      <Field id={`feed-search-${feed.id}`} label="Arama adresi" error={error} hint={`${TEMPLATE_HINT} Boş bırakırsan arama kapanır.`}>
        <Input
          id={`feed-search-${feed.id}`}
          value={value}
          onChange={(e) => setValue(e.target.value)}
          placeholder={TEMPLATE_PLACEHOLDER}
          inputMode="url"
          disabled={saving}
        />
      </Field>
      <div className="flex gap-2">
        <Button size="sm" type="submit" variant="primary" disabled={saving}>
          Kaydet
        </Button>
        <Button size="sm" type="button" variant="ghost" onClick={() => setEditing(false)} disabled={saving}>
          Vazgeç
        </Button>
      </div>
    </form>
  );
}

function PreferencesPanel() {
  const [settings, setSettings] = useState<FeedSettings | null>(null);

  useEffect(() => {
    let cancelled = false;
    ipc.feeds
      .settings()
      .then((s) => !cancelled && setSettings(s))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);

  const save = async (next: FeedSettings) => {
    try {
      setSettings(await ipc.feeds.setSettings(next));
    } catch (err) {
      notify({ tone: "error", title: "Ayar kaydedilemedi", message: errorMessage(err) });
    }
  };

  if (!settings) return null;

  return (
    <Panel>
      <PanelHeader icon={Rss} title="Yenileme, anahtar kelimeler ve gizleme" />
      <div className="flex flex-col gap-5 px-5 pt-2 pb-5">
        <Field id="feed-interval" label="Otomatik yenileme">
          <Select id="feed-interval" className="max-w-[260px]" value={settings.intervalMins} onChange={(e) => void save({ ...settings, intervalMins: Number(e.target.value) })}>
            {INTERVALS.map((i) => (
              <option key={i.mins} value={i.mins}>
                {i.label}
              </option>
            ))}
          </Select>
        </Field>
        <TermEditor
          id="feed-keyword"
          label="Anahtar kelimeler"
          hint="Sürüm Akışı'nda bu ifadeleri (tam sözcük olarak) içeren kartlar etiketle işaretlenir."
          placeholder="ör. nvidia driver"
          noun="anahtar kelimesini"
          terms={settings.keywords}
          onChange={(keywords) => void save({ ...settings, keywords })}
        />
        <TermEditor
          id="feed-blocked"
          label="Gizlenecek başlıklar"
          hint="Başlığında bu ifade (tam sözcük olarak) geçen kayıtlar Sürüm Akışı'ndan ve indeksleyici sonuçlarından sessizce çıkar. Kuralı silince geri gelirler."
          placeholder="ör. haftalık fırsatlar"
          noun="gizleme kuralını"
          terms={settings.blocked}
          onChange={(blocked) => void save({ ...settings, blocked })}
        />
      </div>
    </Panel>
  );
}

/** A short list of words or phrases: add one, remove any. */
function TermEditor({
  id,
  label,
  hint,
  placeholder,
  noun,
  terms,
  onChange,
}: {
  id: string;
  label: string;
  hint: string;
  placeholder: string;
  noun: string;
  terms: string[];
  onChange: (terms: string[]) => void;
}) {
  const [draft, setDraft] = useState("");
  const add = (e: FormEvent) => {
    e.preventDefault();
    const word = draft.trim();
    if (word === "") return;
    setDraft("");
    onChange([...terms, word]);
  };
  return (
    <div>
      <form onSubmit={add} className="flex items-end gap-2">
        <Field id={id} label={label} hint={hint} className="max-w-[420px] flex-1">
          <Input id={id} value={draft} onChange={(e) => setDraft(e.target.value)} placeholder={placeholder} maxLength={60} />
        </Field>
        <Button type="submit" disabled={draft.trim() === ""} className="mb-[26px]">
          Ekle
        </Button>
      </form>
      {terms.length > 0 ? (
        <ul className="mt-3 flex flex-wrap gap-2">
          {terms.map((term) => (
            <li key={term} className="inline-flex items-center gap-1 rounded-md border border-hairline bg-elevated py-0.5 pr-1 pl-2.5 text-[13px] text-foreground">
              {term}
              <button
                type="button"
                aria-label={`${term} ${noun} kaldır`}
                onClick={() => onChange(terms.filter((w) => w !== term))}
                className="grid size-5 place-items-center rounded text-faint outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
              >
                <X className="size-3.5" aria-hidden />
              </button>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
