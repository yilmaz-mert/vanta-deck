import { Plus, Rss, Trash2, X } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { formatAgo } from "@/app/cloud";
import { useFeeds } from "@/app/feeds";
import { notify } from "@/app/notices";
import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { errorMessage, type FeedSettings, ipc } from "@/lib/tauri";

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
  const [error, setError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);

  const add = async (e: FormEvent) => {
    e.preventDefault();
    if (adding || url.trim() === "") return;
    setAdding(true);
    setError(null);
    try {
      const feed = await ipc.feeds.add(url.trim());
      setUrl("");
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
      <form onSubmit={(e) => void add(e)} className="flex items-start gap-2 px-5 pt-2">
        <Field id="feed-url" label="RSS / Atom / JSON Feed adresi" error={error} hint="Yalnızca https:// adresleri; yerel ağ adresleri reddedilir." className="flex-1">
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
        <Button type="submit" variant="primary" className="mt-[22px]" disabled={adding || url.trim() === ""}>
          <Plus />
          {adding ? "Ekleniyor…" : "Ekle"}
        </Button>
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
          hint="Haberlerde bu ifadeler (tam sözcük olarak) geçince “Anahtar kelimelerim” süzgecinde görünür."
          placeholder="ör. nvidia driver"
          noun="anahtar kelimesini"
          terms={settings.keywords}
          onChange={(keywords) => void save({ ...settings, keywords })}
        />
        <TermEditor
          id="feed-blocked"
          label="Gizlenecek başlıklar"
          hint="Başlığında bu ifade (tam sözcük olarak) geçen haberler listeden, okunmamış sayısından ve rozetten çıkar. Kuralı silince haberler geri gelir."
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
