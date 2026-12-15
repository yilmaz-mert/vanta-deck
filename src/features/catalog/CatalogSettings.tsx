import { Boxes, Plus, RefreshCw, Trash2 } from "lucide-react";
import { type FormEvent, useState } from "react";
import { formatAgo } from "@/app/cloud";
import { useCatalog } from "@/app/catalog";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Switch } from "@/components/ui/switch";
import { formatCount, getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { describeError } from "@/lib/error-text";
import { type CatalogSource, errorMessage, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/** Settings › Repack Oyunlar › JSON catalog sources: add, switch, refresh one, remove (asked first). */
export function CatalogSourcesPanel() {
  const t = useT();
  const s = t.catalog.settings;
  const sources = useCatalog((st) => st.sources);
  const loadError = useCatalog((st) => st.loadError);
  const [url, setUrl] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);

  const add = async (e: FormEvent) => {
    e.preventDefault();
    if (adding || url.trim() === "") return;
    setAdding(true);
    setError(null);
    try {
      const source = await ipc.catalog.addSource(url.trim());
      setUrl("");
      const t = getT().catalog.settings;
      notify({ tone: "success", title: t.added(source.name), message: t.entries(source.itemCount) });
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setAdding(false);
    }
  };

  return (
    <Panel>
      <PanelHeader icon={Boxes} title={s.title} />
      <p className="px-5 text-[12.5px] leading-relaxed text-muted-foreground">{s.intro}</p>
      <form onSubmit={(e) => void add(e)} className="flex flex-wrap items-start gap-2 px-5 pt-3">
        <Field id="catalog-url" label={s.url} error={error} hint={s.urlHint} className="min-w-[260px] flex-1">
          <Input
            id="catalog-url"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            placeholder={s.urlPlaceholder}
            inputMode="url"
            aria-describedby={error ? "catalog-url-error" : "catalog-url-hint"}
            disabled={adding}
          />
        </Field>
        <Button type="submit" variant="primary" disabled={adding || url.trim() === ""} className="mt-[22px]">
          <Plus aria-hidden />
          {adding ? s.adding : s.add}
        </Button>
      </form>
      <ul className="mt-4 flex flex-col px-5 pb-4">
        {sources === null && loadError !== null ? (
          <li className="flex items-center gap-3 py-3 text-[13px] text-destructive">
            <span role="alert" className="min-w-0 flex-1">
              {loadError}
            </span>
            <Button size="sm" onClick={() => void useCatalog.getState().load()}>
              {t.common.retry}
            </Button>
          </li>
        ) : sources === null ? (
          <li className="py-3 text-[13px] text-muted-foreground">{s.loading}</li>
        ) : sources.length === 0 ? (
          <li className="py-3 text-[13px] text-muted-foreground">{s.empty}</li>
        ) : (
          sources.map((source) => <SourceRow key={source.id} source={source} />)
        )}
      </ul>
    </Panel>
  );
}

function SourceRow({ source }: { source: CatalogSource }) {
  const t = useT();
  const s = t.catalog.settings;
  const [busy, setBusy] = useState<"toggle" | "refresh" | "remove" | null>(null);
  const [asking, setAsking] = useState(false);

  const run = async (kind: "toggle" | "refresh" | "remove", work: () => Promise<unknown>, failed: string) => {
    if (busy) return;
    setBusy(kind);
    try {
      await work();
    } catch (err) {
      notify({ tone: "error", title: failed, message: errorMessage(err) });
    } finally {
      setBusy(null);
    }
  };

  return (
    <li className={cn("flex items-center gap-3 border-t border-hairline py-3", !source.enabled && "opacity-70")}>
      <div className="min-w-0 flex-1">
        <p className="truncate text-[13px] font-medium text-foreground">{source.name}</p>
        <p className="numeric truncate text-[12px] text-faint" title={source.url}>
          {source.url}
        </p>
        {source.lastError ? (
          <p role="alert" className="mt-0.5 text-[12px] text-destructive">
            {s.lastFailed(describeError(source.lastError, source.lastErrorCode, t))}
          </p>
        ) : null}
        <p className="mt-0.5 text-[12px] text-muted-foreground">
          <Rich text={s.items} values={{ count: <span className="numeric">{formatCount(source.itemCount)}</span> }} /> ·{" "}
          {source.lastFetchedAt === null ? s.neverRefreshed : s.refreshedAgo(formatAgo(source.lastFetchedAt))}
        </p>
      </div>
      <Switch
        checked={source.enabled}
        disabled={busy !== null}
        aria-label={s.enabledOf(source.name)}
        onCheckedChange={(enabled) => void run("toggle", () => ipc.catalog.toggleSource(source.id, enabled), getT().catalog.settings.toggleFailed)}
      />
      <Button
        size="icon"
        variant="ghost"
        disabled={busy !== null}
        aria-label={s.refreshOf(source.name)}
        title={s.refresh}
        onClick={() => void run("refresh", () => refreshOne(source), getT().catalog.settings.refreshFailed(source.name))}
      >
        <RefreshCw className={cn(busy === "refresh" && "animate-spin")} />
      </Button>
      <Button
        size="icon"
        variant="ghost"
        disabled={busy !== null}
        aria-label={s.removeOf(source.name)}
        title={s.remove}
        className="hover:text-destructive"
        onClick={() => setAsking(true)}
      >
        <Trash2 />
      </Button>
      <RemoveSourceDialog
        source={asking ? source : null}
        removing={busy === "remove"}
        onClose={() => setAsking(false)}
        onRemove={() => void run("remove", () => ipc.catalog.removeSource(source.id), getT().catalog.settings.removeFailed(source.name)).then(() => setAsking(false))}
      />
    </li>
  );
}

/** Which catalog goes and what with it; the address stays readable, the app knows no other way back to it. */
function RemoveSourceDialog({
  source,
  removing,
  onClose,
  onRemove,
}: {
  source: CatalogSource | null;
  removing: boolean;
  onClose: () => void;
  onRemove: () => void;
}) {
  const t = useT();
  const s = t.catalog.settings;
  return (
    <Dialog open={source !== null} onOpenChange={(open) => !open && !removing && onClose()}>
      {source ? (
        <DialogContent size="sm" title={s.removeTitle(source.name)} description={s.removeBody(formatCount(source.itemCount))}>
          <DialogBody>
            <p className="text-[12px] text-faint">{s.removeAddress}</p>
            <p className="numeric mt-1 text-[12px] leading-relaxed break-all text-muted-foreground select-text">{source.url}</p>
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button variant="ghost" autoFocus onClick={onClose} disabled={removing}>
              {t.common.cancel}
            </Button>
            <Button variant="primary" onClick={onRemove} disabled={removing}>
              {removing ? <VantaLoader tone="mono" /> : <Trash2 />}
              {s.remove}
            </Button>
          </DialogFooter>
        </DialogContent>
      ) : null}
    </Dialog>
  );
}

/** One source; its own error (if any) shows on the row after the change event. */
async function refreshOne(source: CatalogSource): Promise<void> {
  const report = await ipc.catalog.refresh(source.id);
  const t = getT().catalog.notices;
  if (report.failed === 0) notify({ tone: "success", title: t.refreshed, message: t.refreshedDetail(report.updated, report.unchanged) });
}
