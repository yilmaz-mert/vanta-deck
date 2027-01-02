import { ListFilter } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTitle, PopoverTrigger } from "@/components/ui/popover";
import { Select } from "@/components/ui/select";
import { ToggleRow } from "@/components/ui/toggle-row";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";
import { filtersOn, type Narrow } from "./watch-catalog-view";

/**
 * Every filter behind one button, which says how many are on. Genre and decade are offered only when
 * the catalog names any: an empty choice is not shown. Nothing here moves the row of the page.
 */
export function FilterPopover({
  narrow,
  genres,
  decades,
  onChange,
  onClear,
}: {
  narrow: Narrow;
  genres: readonly string[];
  decades: readonly number[];
  onChange: (patch: Partial<Narrow>) => void;
  onClear: () => void;
}) {
  const w = useT().watchCatalog;
  const on = filtersOn(narrow);
  return (
    <Popover>
      <PopoverTrigger asChild>
        {/* As wide with a number as without: the row stands still. */}
        <Button
          className={cn("w-[60px] shrink-0 justify-start @4xl:w-[112px]", on > 0 && "border-hairline-strong bg-row-selected text-foreground")}
          aria-label={on > 0 ? w.filterOn(on) : w.filter}
          title={w.filter}
        >
          <ListFilter aria-hidden />
          {/* Where the row is narrow, only how many are on. */}
          <span className="hidden tabular-nums @4xl:inline">{on > 0 ? w.filterOn(on) : w.filter}</span>
          {on > 0 ? <span className="tabular-nums @4xl:hidden">{on}</span> : null}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-[320px] p-4">
        <div className="flex h-7 items-center justify-between">
          <PopoverTitle className="text-[13px] font-semibold text-foreground">{w.filters.title}</PopoverTitle>
          {on > 0 ? (
            <Button size="sm" variant="ghost" className="-mr-2" onClick={onClear}>
              {w.filters.clear}
            </Button>
          ) : null}
        </div>
        <div className="mt-3 flex flex-col gap-4">
          <ToggleRow title={w.filters.fresh} hint={w.filters.freshHint} checked={narrow.fresh} disabled={false} onChange={(fresh) => onChange({ fresh })} />
          <ToggleRow title={w.filters.batch} hint={w.filters.batchHint} checked={narrow.batch} disabled={false} onChange={(batch) => onChange({ batch })} />
          {genres.length === 0 && decades.length === 0 ? null : (
            <div className="flex gap-2 border-t border-hairline pt-4">
              {genres.length === 0 ? null : (
                <Select
                  aria-label={w.genre}
                  className="min-w-0 flex-1"
                  narrows={narrow.genre !== null}
                  value={narrow.genre ?? ""}
                  onValueChange={(v) => onChange({ genre: v === "" ? null : v })}
                  options={[{ value: "", label: w.anyGenre }, ...genres.map((g) => ({ value: g, label: g }))]}
                />
              )}
              {decades.length === 0 ? null : (
                <Select
                  aria-label={w.year}
                  className="min-w-0 flex-1"
                  narrows={narrow.decade !== null}
                  value={narrow.decade === null ? "" : String(narrow.decade)}
                  onValueChange={(v) => onChange({ decade: v === "" ? null : Number(v) })}
                  options={[{ value: "", label: w.anyYear }, ...decades.map((d) => ({ value: String(d), label: w.decade(d) }))]}
                />
              )}
            </div>
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
