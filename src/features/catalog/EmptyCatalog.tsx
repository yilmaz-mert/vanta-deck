import { Boxes, Check, CircleAlert, Link, ListPlus, Plus, RotateCcw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useCatalog } from "@/app/catalog";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { BusyButton } from "@/components/ui/busy-button";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { useT } from "@/i18n";
import { revealSoon } from "@/lib/reveal";
import { errorMessage, ipc, type SuggestedCatalog } from "@/lib/tauri";
import { notAdded } from "./bulk-add";
import { useBulkAdd } from "./bulk-store";

/**
 * The catalog page before the first catalog: the suggested list is fetched only when asked for, its names
 * stand here before anything is added, and one button adds them all. `onAdding`: the page keeps this up
 * until the last one is through, not only until the first is there.
 */
export function EmptyCatalog({ onAdding }: { onAdding: (adding: boolean) => void }) {
  const t = useT().catalog;
  const e = t.empty;
  const openSettings = useUiStore((s) => s.openSettings);
  const sources = useCatalog((s) => s.sources);
  const running = useBulkAdd((b) => b.running);
  const addSuggested = useBulkAdd((b) => b.addSuggested);
  const [list, setList] = useState<SuggestedCatalog[] | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const panel = useRef<HTMLDivElement>(null);

  // The button that was pressed is gone: the keyboard goes on from the list.
  useEffect(() => {
    if (list === null) return;
    // Unless it has gone on elsewhere meanwhile (Settings, the palette).
    if (document.activeElement !== null && document.activeElement !== document.body) return;
    panel.current?.focus({ preventScroll: true });
    revealSoon(panel);
  }, [list]);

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

  const add = async (items: readonly SuggestedCatalog[]) => {
    onAdding(true);
    try {
      await addSuggested(items);
    } finally {
      onAdding(false);
    }
  };

  const fresh = list === null ? [] : notAdded(list, sources ?? []);

  return (
    <EmptyState className="mt-6" icon={Boxes} art="ensoOpen" title={e.title} description={e.body}>
      {list === null ? (
        <BusyButton
          className="mt-5 min-w-48"
          variant="primary"
          busy={loading || running !== null}
          disabled={loading || running !== null}
          icon={error === null ? <ListPlus aria-hidden /> : <RotateCcw aria-hidden />}
          onClick={() => void load()}
        >
          {error === null ? e.fetch : e.again}
        </BusyButton>
      ) : (
        <div ref={panel} tabIndex={-1} role="group" aria-label={t.settings.suggested} className="reveal-in mt-5 w-full max-w-[420px] outline-none">
          <ul className="border-t border-hairline text-left">
            {list.map((c, i) => {
              const added = !fresh.includes(c);
              return (
                <li key={c.url} className="flex h-10 items-center gap-3 border-b border-hairline px-1 text-[13px]">
                  <span className="grid size-4 shrink-0 place-items-center text-muted-foreground" aria-hidden>
                    {added ? <Check className="size-4 text-foreground" /> : running?.index === i + 1 ? <VantaLoader size={14} /> : <Boxes className="size-4" />}
                  </span>
                  <span className="min-w-0 flex-1 truncate text-foreground" title={c.name}>
                    {c.name}
                  </span>
                  <span className="shrink-0 text-[12px] text-muted-foreground">{added ? t.settings.suggestedAdded : c.enabled ? null : t.settings.suggestedOff}</span>
                </li>
              );
            })}
          </ul>
          <BusyButton
            className="mt-5 min-w-48 tabular-nums"
            variant="primary"
            busy={running !== null}
            disabled={running !== null || fresh.length === 0}
            icon={<Plus aria-hidden />}
            onClick={() => void add(fresh)}
          >
            {running ? e.adding(running.index, running.total) : e.addAll}
          </BusyButton>
          {list.some((c) => !c.enabled) ? <p className="mt-3 text-[12px] text-muted-foreground">{e.offNote}</p> : null}
        </div>
      )}
      <Button variant="ghost" size="sm" className="mt-3" onClick={() => openSettings("catalog", "catalog-sources")}>
        <Link aria-hidden />
        {e.own}
      </Button>
      <p role="status" className="sr-only">
        {running ? e.adding(running.index, running.total) : null}
      </p>
      {/* Last: what is above keeps its place when it comes. */}
      {error !== null ? (
        <p role="alert" className="mt-3 flex max-w-[50ch] items-start gap-2 text-[12px] leading-relaxed text-destructive">
          <CircleAlert className="mt-[3px] size-3.5 shrink-0" aria-hidden />
          {error}
        </p>
      ) : null}
    </EmptyState>
  );
}
