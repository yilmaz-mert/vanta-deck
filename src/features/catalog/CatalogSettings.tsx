import { ChevronDown, ListPlus, Plus, RefreshCw, Trash2, X } from "lucide-react";
import { type FormEvent, useId, useRef, useState } from "react";
import { formatAgo } from "@/app/cloud";
import { refreshCatalog, useCatalog } from "@/app/catalog";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { BusyButton } from "@/components/ui/busy-button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Figure } from "@/components/ui/figure";
import { Field, Input, Textarea } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Switch } from "@/components/ui/switch";
import { formatCount, getT, useT } from "@/i18n";
import { Dot, Rich } from "@/i18n/rich";
import { describeError } from "@/lib/error-text";
import { formatWholePercent } from "@/lib/format";
import { type CatalogSource, type CatalogToolState, errorMessage, ipc, type SuggestedCatalog } from "@/lib/tauri";
import { revealSoon } from "@/lib/reveal";
import { cn } from "@/lib/utils";
import { notAdded, parseAddresses } from "./bulk-add";
import { useBulkAdd } from "./bulk-store";
import { toolShare } from "./catalog-view";

/** Settings › Katalog Kaynakları: the catalog's own source, and below it the JSON catalogs the user adds. */
export function CatalogSourcesPanel() {
  const tool = useCatalog((st) => st.tool);
  const own = useCatalog((st) => st.sources?.find((source) => source.id === st.tool?.sourceId));
  return (
    <div className="flex flex-col gap-4">
      {tool !== null && own ? <OwnSource source={own} tool={tool} /> : null}
      <JsonSources />
    </div>
  );
}

/** Read by the user's own tool, once a day and when asked. Switched off, the tool never runs. */
function OwnSource({ source, tool }: { source: CatalogSource; tool: CatalogToolState }) {
  const t = useT();
  const s = t.catalog.settings;
  const refreshing = useCatalog((st) => st.refreshing);
  const [toggling, setToggling] = useState(false);
  const running = tool.step !== null;
  const share = toolShare(tool.step);

  const toggle = async (enabled: boolean) => {
    if (toggling) return;
    setToggling(true);
    try {
      await ipc.catalog.toggleSource(source.id, enabled);
    } catch (err) {
      notify({ tone: "error", title: getT().catalog.settings.toggleFailed, message: errorMessage(err) });
    } finally {
      setToggling(false);
    }
  };

  return (
    <Panel data-setting="catalog-own">
      <PanelHeader title={source.name} aside={<Switch checked={source.enabled} disabled={toggling} aria-label={s.enabledOf(source.name)} onCheckedChange={(on) => void toggle(on)} />} />
      <p className="px-5 text-[12px] leading-relaxed text-muted-foreground">{s.ownIntro}</p>
      <div className="flex items-center gap-3 px-5 pt-3 pb-4">
        <div className="min-w-0 flex-1 text-[12px] text-muted-foreground">
          <p className="flex h-5 items-center gap-2">
            {tool.step !== null ? (
              <>
                <VantaLoader size={14} />
                {t.catalog.first.steps[tool.step.phase]}
                {share !== null ? <span className="numeric text-foreground"><Figure>{formatWholePercent(Math.floor(share * 100))}</Figure></span> : null}
              </>
            ) : (
              <span className="truncate">
                <Rich text={s.items} values={{ count: <span className="tabular-nums">{formatCount(source.itemCount)}</span> }} />
                <Dot />
                {source.lastFetchedAt === null ? s.neverRefreshed : s.refreshedAgo(formatAgo(source.lastFetchedAt))}
                {tool.version !== null ? (
                  <>
                    <Dot />
                    <Rich text={s.toolVersion} values={{ version: <span className="numeric">{tool.version}</span> }} />
                  </>
                ) : null}
              </span>
            )}
          </p>
          {source.lastError && !running ? (
            <p role="alert" className="mt-0.5 text-destructive">
              {s.lastFailed(describeError(source.lastError, source.lastErrorCode, t))}
            </p>
          ) : null}
        </div>
        <Button size="sm" disabled={!source.enabled || running || refreshing} onClick={() => void refreshCatalog(source.id)}>
          <RefreshCw aria-hidden />
          {s.refresh}
        </Button>
      </div>
    </Panel>
  );
}

/** Add, switch, refresh one, remove (asked first). */
function JsonSources() {
  const t = useT();
  const s = t.catalog.settings;
  const all = useCatalog((st) => st.sources);
  const sources = all?.filter((source) => source.kind === "json") ?? null;
  const loadError = useCatalog((st) => st.loadError);
  const [url, setUrl] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const bulkRunning = useBulkAdd((b) => b.running !== null);

  const add = async (e: FormEvent) => {
    e.preventDefault();
    if (adding || bulkRunning || url.trim() === "") return;
    setAdding(true);
    setError(null);
    try {
      const source = await ipc.catalog.addSource(url.trim(), true);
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
    <Panel data-setting="catalog-sources">
      <PanelHeader title={s.title} />
      <p className="px-5 text-[12px] leading-relaxed text-muted-foreground">{s.intro}</p>
      <Suggested disabled={adding} />
      <form onSubmit={(e) => void add(e)} className="flex flex-wrap items-start gap-2 px-5 pt-3">
        <Field id="catalog-url" label={s.url} error={error} hint={adding ? <Verifying /> : s.urlHint} className="min-w-[260px] flex-1">
          <Input
            id="catalog-url"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            placeholder={s.urlPlaceholder}
            inputMode="url"
            aria-invalid={error ? true : undefined}
            aria-describedby={error ? "catalog-url-error" : "catalog-url-hint"}
            disabled={adding}
          />
        </Field>
        <BusyButton busy={adding} icon={<Plus aria-hidden />} type="submit" disabled={adding || bulkRunning || url.trim() === ""} className="mt-[22px]">
          {s.add}
        </BusyButton>
      </form>
      <BulkAdd disabled={adding} />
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

/**
 * The suggested catalogs (Step 16.25): Vanta Deck's list on GitHub, read when asked, and the ones not
 * added yet in one click. They come switched off: the catalog has its own source.
 */
function Suggested({ disabled }: { disabled: boolean }) {
  const s = useT().catalog.settings;
  const sources = useCatalog((st) => st.sources);
  const running = useBulkAdd((b) => b.running);
  const addSuggested = useBulkAdd((b) => b.addSuggested);
  const [list, setList] = useState<SuggestedCatalog[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = async () => {
    setLoading(true);
    setError(null);
    try {
      setList(await ipc.catalog.suggested());
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setLoading(false);
    }
  };

  const fresh = list === null ? [] : notAdded(list, sources ?? []);
  return (
    <div data-setting="catalog-suggested" className="mx-5 mt-3 rounded-lg border border-card-border px-4 py-3">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-medium text-foreground">{s.suggested}</p>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">{s.suggestedHint}</p>
        </div>
        {list === null ? (
          <BusyButton busy={loading} icon={<ListPlus aria-hidden />} size="sm" onClick={() => void load()}>
            {s.suggestedShow}
          </BusyButton>
        ) : fresh.length === 0 ? (
          <span className="text-[12px] text-muted-foreground">{s.suggestedAllAdded}</span>
        ) : (
          <BusyButton
            busy={running !== null}
            icon={<Plus aria-hidden />}
            size="sm"
            variant="primary"
            disabled={disabled || running !== null}
            onClick={() => void addSuggested(fresh)}
          >
            {s.suggestedAddAll(fresh.length)}
          </BusyButton>
        )}
      </div>
      {error ? (
        <p role="alert" className="mt-2 text-[12px] text-destructive">
          {error}
        </p>
      ) : null}
      {running ? (
        <p className="mt-2 text-[12px]">
          <Verifying step={`${running.index}/${running.total}`} />
        </p>
      ) : null}
      {list !== null && list.length > 0 ? (
        <ul className="mt-2.5 grid gap-x-8 gap-y-1 @xl:grid-cols-2">
          {list.map((c) => {
            const added = !fresh.includes(c);
            return (
              <li key={c.url} className="flex min-w-0 items-baseline gap-3 text-[12px]">
                <span className={cn("truncate", added ? "text-faint" : "text-foreground")}>{c.name}</span>
                <span className="ml-auto shrink-0 text-faint">{added ? s.suggestedAdded : null}</span>
              </li>
            );
          })}
        </ul>
      ) : null}
    </div>
  );
}

/** A download, and — behind Cloudflare — up to nine quiet seconds of its browser check. */
function Verifying({ step }: { step?: string }) {
  const s = useT().catalog.settings;
  return (
    <span role="status" className="flex items-center gap-2 text-muted-foreground">
      <VantaLoader size={14} />
      {s.verifying}
      {step ? <span className="tabular-nums">{step}</span> : null}
    </span>
  );
}

/** Folded away: several addresses at once, added in turn, with a summary of what failed and why. */
function BulkAdd({ disabled }: { disabled: boolean }) {
  const t = useT();
  const s = t.catalog.settings;
  const { text, onlyFirstOn, running, result, setText, setOnlyFirstOn, dismiss, start } = useBulkAdd();
  const [open, setOpen] = useState(running !== null || result !== null || text !== "");
  const panel = useId();
  const shown = useRef<HTMLDivElement>(null);
  const count = parseAddresses(text).length;
  return (
    <div data-setting="catalog-bulk" className="px-5 pt-2">
      <Button
        size="sm"
        variant="ghost"
        aria-expanded={open}
        aria-controls={panel}
        onClick={() => {
          if (!open) revealSoon(shown);
          setOpen(!open);
        }}
        className="-ml-3"
      >
        <ChevronDown aria-hidden className={cn("transition-transform duration-150", open && "rotate-180")} />
        {s.bulkAdd}
      </Button>
      {open ? (
        <div id={panel} ref={shown} className="reveal-in pt-2">
          <Field id="catalog-bulk" label={s.bulkLabel} hint={running ? <Verifying step={`${running.index}/${running.total}`} /> : s.bulkHint}>
            <Textarea
              id="catalog-bulk"
              rows={4}
              wrap="off"
              value={text}
              onChange={(e) => setText(e.target.value)}
              placeholder={`${s.urlPlaceholder}\n${s.urlPlaceholder.replace(".json", "-2.json")}`}
              spellCheck={false}
              aria-describedby="catalog-bulk-hint"
              disabled={running !== null}
              className="numeric"
            />
          </Field>
          <div className="mt-2 flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
            <label className="flex min-w-0 cursor-pointer items-center gap-2.5 text-[12px] text-muted-foreground">
              <Switch checked={onlyFirstOn} onCheckedChange={setOnlyFirstOn} disabled={running !== null} aria-describedby="catalog-bulk-first-hint" />
              <span>
                {s.bulkOnlyFirst}
                <span id="catalog-bulk-first-hint" className="sr-only">
                  {s.bulkOnlyFirstHint}
                </span>
              </span>
            </label>
            <BusyButton busy={running !== null} icon={<Plus aria-hidden />} size="sm" onClick={() => void start()} disabled={disabled || running !== null || count === 0}>
              {s.bulkStart(count)}
            </BusyButton>
          </div>
          {result ? (
            <div role="status" className="mt-3 rounded-lg border border-card-border py-2.5 pr-2 pl-3 text-[12px]">
              <div className="flex items-center gap-2">
                <p className="min-w-0 flex-1 font-medium text-foreground">{s.bulkDone(result.added, result.failed.length)}</p>
                <Button size="icon" variant="ghost" aria-label={t.common.close} title={t.common.close} onClick={dismiss} className="-my-1.5 size-7">
                  <X aria-hidden />
                </Button>
              </div>
              {result.failed.length > 0 ? (
                <ul className="mt-1.5 flex max-h-40 flex-col gap-1.5 overflow-y-auto pr-1">
                  {result.failed.map((f) => (
                    <li key={f.url} className="min-w-0">
                      <p className="numeric truncate text-muted-foreground select-text" title={f.url}>
                        {f.url}
                      </p>
                      <p className="text-destructive">{f.message}</p>
                    </li>
                  ))}
                </ul>
              ) : null}
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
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
        {source.lastError && busy !== "refresh" ? (
          <p role="alert" className="mt-0.5 text-[12px] text-destructive">
            {s.lastFailed(describeError(source.lastError, source.lastErrorCode, t))}
          </p>
        ) : null}
        <p className="mt-0.5 text-[12px] text-muted-foreground">
          {busy === "refresh" ? (
            <Verifying />
          ) : (
            <>
              <Rich text={s.items} values={{ count: <span className="tabular-nums">{formatCount(source.itemCount)}</span> }} />
              <Dot />
              {source.hasMagnets || source.itemCount === 0 ? null : (
                <span title={s.linksOnlyHint}>
                  {s.linksOnly}
                  <Dot />
                </span>
              )}
              {source.lastFetchedAt === null ? s.neverRefreshed : s.refreshedAgo(formatAgo(source.lastFetchedAt))}
            </>
          )}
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
        variant="quietDanger"
        disabled={busy !== null}
        aria-label={s.removeOf(source.name)}
        title={s.remove}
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
        <DialogContent size="sm" title={s.removeTitle(source.name)} description={<span className="tabular-nums">{s.removeBody(formatCount(source.itemCount))}</span>}>
          <DialogBody>
            <p className="text-[12px] text-faint">{s.removeAddress}</p>
            <p className="numeric mt-1 text-[12px] leading-relaxed break-all text-muted-foreground select-text">{source.url}</p>
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button variant="ghost" autoFocus onClick={onClose} disabled={removing}>
              {t.common.cancel}
            </Button>
            <Button variant="danger" onClick={onRemove} disabled={removing}>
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
  if (report.failed === 0) notify({ tone: "success", title: t.refreshed, message: t.refreshedDetail(report.updated, report.unchanged, report.added) });
}
