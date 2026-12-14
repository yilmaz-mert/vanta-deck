import { ArrowDown, ArrowUp, FileDown, LoaderCircle, Magnet, Search } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { formatDate } from "@/app/library";
import { notify } from "@/app/notices";
import { formatSize } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { errorMessage, type IndexerResult, ipc } from "@/lib/tauri";
import { categoryName, isConfigured, useIndexer } from "./store";

/** Downloads page: search the user's own indexer, preview a result. */
export function IndexerSearchPanel() {
  const settings = useIndexer((s) => s.settings);
  const keyStored = useIndexer((s) => s.keyStored);
  const load = useIndexer((s) => s.load);
  const openSettings = useUiStore((s) => s.openSettings);

  const configured = isConfigured(settings, keyStored);
  const hasCaps = useIndexer((s) => s.caps !== null);
  const test = useIndexer((s) => s.test);

  useEffect(() => {
    void load();
  }, [load]);

  // Category names come from the indexer; a failure only leaves numbers.
  useEffect(() => {
    if (configured && !hasCaps) void test();
  }, [configured, hasCaps, test]);

  if (settings === null || keyStored === null) return null;

  if (!configured) {
    return (
      <p className="mt-3 flex flex-wrap items-center gap-x-1 text-[12px] text-faint">
        Prowlarr ya da Jackett ile arama için
        <button
          type="button"
          onClick={() => openSettings("downloads")}
          className="rounded text-muted-foreground underline underline-offset-2 outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
        >
          indeksleyici ekle
        </button>
      </p>
    );
  }

  return (
    <Panel className="mt-4">
      <PanelHeader icon={Search} title="İndeksleyicide ara" />
      <div className="px-5 pt-1 pb-4">
        <SearchForm />
        <Results />
      </div>
    </Panel>
  );
}

function SearchForm() {
  const settings = useIndexer((s) => s.settings);
  const caps = useIndexer((s) => s.caps);
  const query = useIndexer((s) => s.query);
  const category = useIndexer((s) => s.category);
  const searching = useIndexer((s) => s.searching);
  const setQuery = useIndexer((s) => s.setQuery);
  const setCategory = useIndexer((s) => s.setCategory);
  const search = useIndexer((s) => s.search);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    void search();
  };

  // Saved defaults first, then whatever the last connection test listed.
  const ids = [...new Set([...(settings?.categories ?? []), ...(caps?.categories.map((c) => c.id) ?? [])])];
  const defaults = settings?.categories.length ? "Varsayılan kategoriler" : "Tüm kategoriler";

  return (
    <form onSubmit={submit} className="flex flex-wrap items-end gap-2">
      <Field id="indexer-query" label="Aranacak başlık" className="min-w-[240px] flex-1">
        <Input
          id="indexer-query"
          type="search"
          value={query}
          maxLength={200}
          onChange={(e) => setQuery(e.target.value)}
          spellCheck={false}
          autoComplete="off"
        />
      </Field>
      <Field id="indexer-category" label="Kategori" className="w-[200px]">
        <Select
          id="indexer-category"
          value={category ?? ""}
          onChange={(e) => setCategory(e.target.value === "" ? null : Number(e.target.value))}
        >
          <option value="">{defaults}</option>
          {ids.map((id) => (
            <option key={id} value={id}>
              {categoryName(caps, id)}
            </option>
          ))}
        </Select>
      </Field>
      <Button type="submit" variant="primary" disabled={searching || query.trim() === ""}>
        {searching ? <LoaderCircle className="animate-spin" aria-hidden /> : <Search />}
        Ara
      </Button>
    </form>
  );
}

function Results() {
  const results = useIndexer((s) => s.results);
  const searching = useIndexer((s) => s.searching);
  const error = useIndexer((s) => s.searchError);
  const showHidden = useIndexer((s) => s.showHidden);
  const setShowHidden = useIndexer((s) => s.setShowHidden);

  if (error) {
    return (
      <p role="alert" className="mt-3 text-[13px] text-destructive">
        {error}
      </p>
    );
  }
  if (searching && results === null) {
    return (
      <p role="status" className="mt-3 text-[13px] text-muted-foreground">
        Aranıyor…
      </p>
    );
  }
  if (results === null) return null;

  const hidden = results.filter((r) => r.hidden).length;
  const shown = showHidden ? results : results.filter((r) => !r.hidden);

  return (
    <div className="mt-4" aria-busy={searching}>
      <p role="status" className="flex flex-wrap items-center gap-x-3 text-[12px] text-muted-foreground">
        <span>
          <span className="numeric">{shown.length}</span> sonuç
        </span>
        {hidden > 0 ? (
          <>
            <span>
              <span className="numeric">{hidden}</span> sonuç Sürüm Akışı'ndaki gizlenecek başlıklara uyduğu için{" "}
              {showHidden ? "gösteriliyor" : "gizlendi"}
            </span>
            <Button size="sm" variant="ghost" className="h-7" onClick={() => setShowHidden(!showHidden)}>
              {showHidden ? "Gizle" : "Göster"}
            </Button>
          </>
        ) : null}
      </p>
      {shown.length === 0 ? (
        <p className="mt-2 text-[13px] text-muted-foreground">Bu aramada sonuç yok; başka bir kelime ya da kategori dene.</p>
      ) : (
        <ul className="mt-2 flex flex-col divide-y divide-hairline" aria-label="Arama sonuçları">
          {shown.map((r) => (
            <ResultRow key={r.id} result={r} />
          ))}
        </ul>
      )}
    </div>
  );
}

function ResultRow({ result: r }: { result: IndexerResult }) {
  const caps = useIndexer((s) => s.caps);
  const [busy, setBusy] = useState(false);
  const Kind = r.kind === "magnet" ? Magnet : FileDown;

  const preview = async () => {
    setBusy(true);
    try {
      await ipc.indexer.download(r.id);
    } catch (e) {
      notify({ tone: "error", title: "Önizleme açılamadı", message: errorMessage(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <li className="flex items-center gap-4 py-2.5">
      <Kind className="size-4 shrink-0 text-faint" aria-label={r.kind === "magnet" ? "Magnet" : ".torrent dosyası"} />
      <div className="min-w-0 flex-1">
        <p className={r.hidden ? "truncate text-[13px] text-muted-foreground select-text" : "truncate text-[13px] text-foreground select-text"} title={r.title}>
          {r.title}
        </p>
        <p className="mt-0.5 flex flex-wrap items-center gap-x-3 text-[12px] text-muted-foreground">
          {r.indexer ? <span className="truncate">{r.indexer}</span> : null}
          {r.category !== null ? <span>{categoryName(caps, r.category)}</span> : null}
          {r.size !== null ? <span className="numeric">{formatSize(r.size)}</span> : null}
          {r.seeders !== null ? (
            <span className="numeric inline-flex items-center gap-1" title="Paylaşan">
              <ArrowUp className="size-3.5" aria-label="Paylaşan" />
              {r.seeders}
            </span>
          ) : null}
          {r.peers !== null ? (
            <span className="numeric inline-flex items-center gap-1" title="Eş">
              <ArrowDown className="size-3.5" aria-label="Eş" />
              {r.peers}
            </span>
          ) : null}
          {r.publishedAt !== null ? <span className="numeric">{formatDate(r.publishedAt)}</span> : null}
        </p>
      </div>
      <Button size="sm" onClick={() => void preview()} disabled={busy}>
        {busy ? <LoaderCircle className="animate-spin" aria-hidden /> : null}
        Önizle
      </Button>
    </li>
  );
}
