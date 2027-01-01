import { CircleHelp, Clapperboard, Download, RotateCw, Search, SearchX } from "lucide-react";
import { Suspense, useDeferredValue, useEffect, useMemo, useState } from "react";
import { readTitles, useMedia, useMinute } from "@/app/media";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Input } from "@/components/ui/input";
import { PageHeader } from "@/components/ui/page-header";
import { Select } from "@/components/ui/select";
import { formatCount, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { formatEta } from "@/lib/format";
import { ipc } from "@/lib/tauri";
import { useSteady } from "@/lib/use-steady";
import { GoOnRow } from "./GoOnRow";
import { useMediaView } from "./media-store";
import { counts, type KindFilter, type MediaSort, pick, SORTS, type TimeLimit, TIMES } from "./media-view";
import { MediaGrid } from "./MediaGrid";
import { TitleDetailView } from "./views";

export function MediaPage() {
  const detailId = useUiStore((s) => s.detailTitleId);
  // Folders may have changed outside; what did comes as an event.
  useEffect(() => void ipc.media.look().catch(() => {}), []);
  return detailId ? (
    <Suspense fallback={null}>
      <TitleDetailView id={detailId} />
    </Suspense>
  ) : (
    <MediaGridView />
  );
}

function MediaGridView() {
  const t = useT();
  const m = t.media;
  const titles = useMedia((s) => s.titles);
  const ready = useMedia((s) => s.ready);
  const failure = useMedia((s) => s.failure);
  const query = useMediaView((s) => s.query);
  const kind = useMediaView((s) => s.kind);
  const time = useMediaView((s) => s.time);
  const sort = useMediaView((s) => s.sort);
  const set = useMediaView((s) => s.set);
  const clear = useMediaView((s) => s.clear);
  const navigate = useUiStore((s) => s.navigate);
  // Typing stays responsive; the grid catches up a frame later.
  const deferredQuery = useDeferredValue(query);
  const now = useMinute();
  const all = titles ?? [];
  const kinds = counts(all);
  const asks = all.filter((x) => x.ask !== null).length;
  // What is filtered for may be gone by now. The questions have a button of their own, also where there is no choice of kinds.
  const shownKind = (kind === "asks" ? asks > 0 : kinds.some((k) => k.kind === kind)) ? kind : "all";
  const visible = useMemo(() => pick(titles ?? [], { query: deferredQuery, kind: shownKind, time, sort }), [titles, deferredQuery, shownKind, time, sort]);
  const waiting = useSteady(titles === null && failure === null);
  const slow = useLong(titles !== null && !ready && all.length === 0);
  // The last question was answered: the next one does not turn the page by itself.
  useEffect(() => {
    if (titles !== null && asks === 0 && kind === "asks") set({ kind: "all" });
  }, [titles, asks, kind, set]);
  const toDownloads = (
    <Button className="mt-5" onClick={() => navigate("downloads")}>
      <Download />
      {m.empty.downloads}
    </Button>
  );

  return (
    <>
      <PageHeader
        title={t.shell.pages.media}
        actions={
          asks > 0 ? (
            <Button size="sm" title={m.asks.how} aria-pressed={shownKind === "asks"} onClick={() => set(shownKind === "asks" ? { kind: "all" } : { kind: "asks", query: "", time: 0 })}>
              <CircleHelp />
              {shownKind === "asks" ? m.asks.all : m.asks.line(asks)}
            </Button>
          ) : null
        }
      />
      <p role="status" className="sr-only">
        {all.length === 0 ? "" : visible.length === 0 ? m.noMatch.title : m.found(visible.length)}
      </p>
      {all.length > 0 ? (
        <>
          <GoOnRow titles={all} now={now} />
          {/* One row at every width, as in the library: only the search gives way. */}
          <div className="mt-6 mb-5 flex items-center gap-2">
            <div className="relative min-w-0 flex-1">
              <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-faint" aria-hidden />
              <Input type="search" aria-label={m.search} placeholder={m.search} value={query} onChange={(e) => set({ query: e.target.value })} className="pl-9 @4xl:pr-28" />
              <span aria-hidden className="pointer-events-none absolute top-1/2 right-3 hidden -translate-y-1/2 text-[12px] text-faint @4xl:block">
                <Rich
                  text={m.count}
                  values={{
                    count: (
                      <span className="tabular-nums text-muted-foreground">
                        {visible.length === all.length ? "" : `${formatCount(visible.length)} / `}
                        {formatCount(all.length)}
                      </span>
                    ),
                  }}
                />
              </span>
            </div>
            {kinds.length > 0 ? (
              <Select
                aria-label={m.kinds.label}
                className="w-auto min-w-[112px] shrink-0"
                value={shownKind}
                onValueChange={(v) => set({ kind: v as KindFilter })}
                options={kinds.map((k) => ({ value: k.kind, label: k.kind === "all" ? m.kinds.all : `${m.kinds[k.kind]} · ${formatCount(k.count)}` }))}
              />
            ) : null}
            <Select
              aria-label={m.time.label}
              className="w-auto min-w-[146px] shrink-0"
              value={String(time)}
              onValueChange={(v) => set({ time: Number(v) as TimeLimit })}
              options={TIMES.map((x) => ({ value: String(x), label: x === 0 ? m.time.any : m.time.within(formatEta(x * 60)) }))}
            />
            <Select aria-label={m.sorting} className="w-auto min-w-[136px] shrink-0" value={sort} onValueChange={(v) => set({ sort: v as MediaSort })} options={SORTS.map((s) => ({ value: s, label: m.sorts[s] }))} />
          </div>
          {visible.length > 0 ? (
            <MediaGrid titles={visible} now={time === 0 ? null : now} />
          ) : (
            <EmptyState icon={SearchX} title={m.noMatch.title} description={deferredQuery.trim() !== "" ? m.noMatch.search(deferredQuery.trim()) : time > 0 ? m.noMatch.time : m.noMatch.kind}>
              <Button className="mt-5" onClick={clear}>
                {m.noMatch.clear}
              </Button>
            </EmptyState>
          )}
        </>
      ) : titles === null || !ready ? (
        failure !== null ? (
          <EmptyState icon={Clapperboard} className="mt-6" title={m.notices.listFailed} description={failure}>
            <Button className="mt-5" onClick={() => void readTitles()}>
              <RotateCw />
              {t.common.retry}
            </Button>
          </EmptyState>
        ) : slow ? (
          <EmptyState icon={Clapperboard} className="mt-6" title={m.waiting.title} description={m.waiting.body}>
            {toDownloads}
          </EmptyState>
        ) : waiting || titles !== null ? (
          <EmptyState icon={Clapperboard} picture={<VantaLoader size={40} />} className="mt-6" title={m.reading.title} description={m.reading.body} />
        ) : null
      ) : (
        <EmptyState icon={Clapperboard} art="media" className="mt-6" title={m.empty.title} description={m.empty.body}>
          {toDownloads}
        </EmptyState>
      )}
    </>
  );
}

/** True once `on` has lasted 15 s: something that is waited for may not come. */
function useLong(on: boolean): boolean {
  const [long, setLong] = useState(false);
  useEffect(() => {
    if (!on) return;
    const timer = setTimeout(() => setLong(true), 15_000);
    return () => {
      clearTimeout(timer);
      setLong(false);
    };
  }, [on]);
  return long;
}
