import { Download, ListVideo } from "lucide-react";
import { memo, useEffect } from "react";
import { useUiStore } from "@/app/ui-store";
import { downloadEntry, wantCover } from "@/app/watch-catalog";
import { GameCover } from "@/components/game/GameCover";
import { TitlePlate } from "@/components/game/TitlePlate";
import { Button } from "@/components/ui/button";
import { dateFormat, useT } from "@/i18n";
import { Dotted } from "@/i18n/rich";
import type { WatchEntry } from "@/lib/tauri";
import { useVirtualList } from "@/lib/use-virtual-list";
import { dayAge, isFresh, type ListRow, listLine } from "./watch-catalog-view";

/** A day's heading, and an entry: the only two heights in the list. */
const DAY = 44;
const ROW = 64;

/**
 * The catalog as a list: a small picture, the name, how many episodes, when it came, and its button.
 * Read down like a feed of releases; the grid is the other view. Only the rows near the window are drawn.
 */
export const EntryList = memo(function EntryList({ rows, count, since, manyKinds, now }: { rows: readonly ListRow[]; count: number; since: number | null; manyKinds: boolean; now: number }) {
  const w = useT().watchCatalog;
  const list = useVirtualList(rows.map((row) => ("day" in row ? DAY : ROW)));
  const drawn: { row: ListRow; top: number; at: number }[] = [];
  // Its place among the entries, for the screen reader: the headings are not counted.
  let at = 0;
  for (let i = 0; i < rows.length; i++) {
    const row = rows[i];
    if (row === undefined) continue;
    if ("entry" in row) at++;
    if (i >= list.first && i <= list.last) drawn.push({ row, top: list.tops[i] ?? 0, at });
  }
  return (
    <div ref={list.ref} role="list" aria-label={w.list} className="relative" style={{ height: list.total }}>
      {drawn.map(({ row, top, at: place }) =>
        "day" in row ? (
          <DayHeading key={`d${row.day}`} day={row.day} month={row.month} now={now} top={top} />
        ) : (
          <EntryRow key={row.entry.id} entry={row.entry} top={top} at={place} of={count} fresh={isFresh(row.entry, since)} manyKinds={manyKinds} now={now} />
        ),
      )}
    </div>
  );
});

function DayHeading({ day, month, now, top }: { day: number; month: boolean; now: number; top: number }) {
  const w = useT().watchCatalog;
  const age = dayAge(day, now);
  const date = new Date(day);
  const text = month
    ? dateFormat({ month: "long", year: "numeric" }).format(date)
    : age === "today"
      ? w.days.today
      : age === "yesterday"
        ? w.days.yesterday
        : dateFormat({ weekday: "long", day: "numeric", month: "long" }).format(date);
  return (
    <div aria-hidden className="absolute inset-x-0 flex items-end pb-2" style={{ top, height: DAY }}>
      <h2 className="text-[12px] font-medium text-muted-foreground">{text}</h2>
    </div>
  );
}

/** When it came: the hour within the last two days, else the day. */
function whenText(addedAt: number, now: number): string {
  const age = dayAge(new Date(addedAt * 1000).setHours(0, 0, 0, 0), now);
  const date = new Date(addedAt * 1000);
  return age === "today" || age === "yesterday" ? dateFormat({ hour: "2-digit", minute: "2-digit" }).format(date) : dateFormat({ day: "numeric", month: "short" }).format(date);
}

const EntryRow = memo(function EntryRow({ entry, top, at, of, fresh, manyKinds, now }: { entry: WatchEntry; top: number; at: number; of: number; fresh: boolean; manyKinds: boolean; now: number }) {
  const m = useT();
  const w = m.watchCatalog;
  const openEntry = useUiStore((s) => s.openEntry);
  const { id, name, coverWaits } = entry;
  const line = listLine(entry, m, manyKinds);
  useEffect(() => (coverWaits ? wantCover(id) : undefined), [id, coverWaits]);
  return (
    <article role="listitem" aria-posinset={at} aria-setsize={of} className="group absolute inset-x-0 flex items-center gap-3.5 border-t border-hairline px-1" style={{ top, height: ROW }}>
      <div className="w-9 shrink-0 overflow-hidden rounded-[5px] border border-hairline">
        <GameCover game={{ id, title: name, coverPath: entry.coverPath }} plate={<TitlePlate id={id} kind={entry.kind} />} />
      </div>
      <div className="min-w-0 flex-1">
        <h3 className="flex min-w-0 items-center gap-2 text-[13px] font-medium text-foreground">
          {/* The whole row opens the page; the button beside it stands above this. */}
          <button
            type="button"
            data-cover-id={id}
            onClick={() => openEntry(id)}
            aria-label={m.media.card.open(name)}
            className="min-w-0 truncate text-left outline-none after:absolute after:inset-0 after:rounded-md after:content-[''] group-hover:after:bg-row-selected/40 focus-visible:after:ring-2 focus-visible:after:ring-ring"
            title={name}
          >
            {name}
          </button>
          {fresh ? (
            <span className="relative shrink-0 text-[11px] font-medium text-brand">
              <span aria-hidden className="mr-1 inline-block size-1.5 -translate-y-px rounded-full bg-brand align-middle" />
              {w.fresh}
            </span>
          ) : null}
        </h3>
        <p className="mt-0.5 truncate text-[12px] tabular-nums text-faint" title={line}>
          <Dotted text={line} />
        </p>
      </div>
      <p className="w-16 shrink-0 text-right text-[12px] tabular-nums text-muted-foreground">{whenText(entry.addedAt, now)}</p>
      <div className="relative w-[124px] shrink-0">
        {entry.offer === "one" ? (
          <Button size="sm" variant="secondary" className="w-full" aria-label={w.downloadOf(name)} onClick={() => downloadEntry(id)}>
            <Download aria-hidden />
            {w.download}
          </Button>
        ) : entry.offer === "parts" ? (
          <Button size="sm" variant="ghost" className="w-full" aria-label={w.chooseOf(name)} onClick={() => openEntry(id)}>
            <ListVideo aria-hidden />
            {w.choose}
          </Button>
        ) : (
          <p className="flex h-8 items-center justify-center text-[12px] text-faint">{w.noLink}</p>
        )}
      </div>
    </article>
  );
});
