import { ChevronDown, FolderOpen, FolderSearch, RotateCw, SearchX } from "lucide-react";
import { type ReactNode, useEffect, useId, useRef, useState } from "react";
import { attempt } from "@/app/library";
import { closeFilmScan, pickAndScanFilms, requestFilmScan } from "@/app/media";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { ToggleRow } from "@/components/ui/toggle-row";
import { formatCount, getT, useT } from "@/i18n";
import { Dotted, Rich } from "@/i18n/rich";
import { formatSize } from "@/lib/format";
import { revealSoon } from "@/lib/reveal";
import { errorMessage, events, ipc, type MediaScan, type ScanGroup, type ScanSeen } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { addAction, startChosen, withAll } from "./scan-view";

type Look = { phase: "looking"; seen: ScanSeen | null } | { phase: "failed"; message: string } | { phase: "done"; scan: MediaScan };

/** What is in a folder, before any of it is added. What is called like a film is ticked; the rest is one line until it is asked for. */
export function ScanDialog({ path }: { path: string }) {
  const t = useT();
  const s = t.media.scan;
  const [look, setLook] = useState<Look>({ phase: "looking", seen: null });
  const [chosen, setChosen] = useState<ReadonlySet<number>>(new Set());
  const [openUnsure, setOpenUnsure] = useState(false);
  const [adding, setAdding] = useState(false);
  const [anime, setAnime] = useState(false);

  useEffect(() => {
    let left = false;
    // The window after this one may ask before this one's end is heard.
    const token = crypto.randomUUID();
    const listening = events.onMediaScan((seen) => !left && setLook((now) => (now.phase === "looking" ? { phase: "looking", seen } : now)));
    ipc.media.scan(path, token).then(
      (scan) => {
        if (left) return;
        setChosen(startChosen(scan.groups));
        setAnime(scan.anime);
        setLook({ phase: "done", scan });
      },
      (e: unknown) => !left && setLook({ phase: "failed", message: errorMessage(e) }),
    );
    return () => {
      left = true;
      void listening.then((stop) => stop());
      void ipc.media.cancelScan(token).catch(() => {});
    };
  }, [path]);

  const scan = look.phase === "done" ? look.scan : null;
  const sure = scan?.groups.filter((g) => g.sure) ?? [];
  const unsure = scan?.groups.filter((g) => !g.sure) ?? [];
  const chosenOf = (groups: readonly ScanGroup[]) => groups.filter((g) => chosen.has(g.id)).length;
  const allChosen = sure.length > 0 && chosenOf(sure) === sure.length;
  const action = scan === null ? "none" : addAction(scan, chosen.size, anime !== scan.anime);
  /** There is nothing to add and nothing to choose: only what the folder is can still be said. */
  const nothing = scan !== null && scan.reads && scan.groups.length === 0;
  const toggle = (group: ScanGroup) => setChosen((now) => withAll(now, [group], !now.has(group.id)));

  const add = async () => {
    if (scan === null) return;
    setAdding(true);
    const n = getT().media.scan;
    const added = await attempt(n.addFailed, () => ipc.media.addFound(scan.token, [...chosen], anime));
    setAdding(false);
    if (added === null) return;
    if (added.titles > 0) notify({ tone: "success", title: n.added(added.titles) });
    else if (!scan.reads) notify({ tone: "success", title: n.folderAdded, message: n.folderAddedHint });
    else if (action === "said") notify({ tone: "success", title: anime ? n.animeOn : n.animeOff });
    else if (chosen.size === 0) notify({ tone: "info", title: n.left, message: n.leftHint });
    closeFilmScan();
  };

  const list = (groups: readonly ScanGroup[]) => (
    <ul>
      {groups.map((group) => (
        <Row key={group.id} group={group} chosen={chosen.has(group.id)} locked={adding} onToggle={() => toggle(group)} />
      ))}
    </ul>
  );
  const notes = scan === null ? [] : [...(scan.known > 0 && scan.groups.length > 0 ? [s.known(scan.known)] : []), ...(scan.discs > 0 ? [s.discs(scan.discs)] : []), ...(scan.cut ? [s.cut] : [])];

  return (
    <Dialog open onOpenChange={(open) => !open && !adding && closeFilmScan()}>
      <DialogContent
        size="lg"
        resizes
        className="overflow-hidden"
        title={s.title}
        description={
          <span className="flex min-w-0 items-center gap-1.5">
            <FolderOpen className="size-3.5 shrink-0" aria-hidden />
            <span className="numeric truncate" title={path}>
              {path}
            </span>
          </span>
        }
      >
        <DialogBody className="px-0 pb-0">
          {look.phase === "looking" ? (
            <div className="flex flex-col items-center gap-3 px-6 py-16 text-[13px] text-muted-foreground">
              <VantaLoader size={20} />
              <p role="status">{s.looking}</p>
              {/* Its line is there from the start: the first number moves nothing. */}
              <p className="h-4 text-[12px] leading-4 tabular-nums text-faint">{look.seen === null ? null : s.seen(look.seen.files, look.seen.videos, formatCount)}</p>
            </div>
          ) : look.phase === "failed" ? (
            <div className="flex flex-col items-center gap-4 px-6 pt-2 pb-8">
              <p role="alert" className="w-full rounded-lg border border-destructive/30 bg-destructive/10 px-4 py-3 text-[13px] text-foreground">
                {s.failed(look.message)}
              </p>
              <div className="flex gap-2">
                <Button onClick={() => requestFilmScan(path)}>
                  <RotateCw aria-hidden />
                  {t.common.retry}
                </Button>
                <OtherFolder />
              </div>
            </div>
          ) : (
            <>
              <div className="border-t border-hairline px-6 py-3">
                <ToggleRow title={s.anime} hint={s.animeHint} checked={anime} disabled={adding} onChange={setAnime} />
              </div>
              {sure.length > 0 ? (
                <div className="flex items-center gap-3 border-y border-hairline px-6 py-2.5 text-[12px] text-muted-foreground">
                  <input id="film-scan-all" type="checkbox" checked={allChosen} disabled={adding} onChange={() => setChosen((now) => withAll(now, sure, !allChosen))} className="size-4 accent-brand-control" />
                  <label htmlFor="film-scan-all" className="flex-1">
                    <Rich
                      text={s.found(sure.length)}
                      values={{
                        found: <span className="tabular-nums text-foreground">{formatCount(sure.length)}</span>,
                        selected: <span className="tabular-nums text-foreground">{formatCount(chosenOf(sure))}</span>,
                      }}
                    />
                  </label>
                </div>
              ) : (
                <div className="flex flex-col items-center gap-2 px-6 py-12 text-center">
                  <SearchX className="size-5 text-faint" aria-hidden />
                  <p className="text-[15px] font-medium text-foreground">{look.scan.known > 0 ? s.noneNew : s.none}</p>
                  <p className="max-w-[56ch] text-[13px] leading-relaxed text-muted-foreground">{look.scan.reads ? s.noneReads : s.noneAdd}</p>
                  {look.scan.known > 0 && look.scan.groups.length === 0 ? <p className="text-[12px] text-faint">{s.known(look.scan.known)}</p> : null}
                  <div className="mt-3">
                    <OtherFolder disabled={adding} />
                  </div>
                </div>
              )}
              {list(sure)}
              {unsure.length > 0 ? (
                <Folded closed={s.unsure(unsure.length)} title={s.unsureTitle} count={unsure.length} ticked={chosenOf(unsure)} open={openUnsure} onOpenChange={setOpenUnsure}>
                  <p className="px-6 pb-2 text-[12px] leading-relaxed text-muted-foreground">{s.unsureHint}</p>
                  {list(unsure)}
                </Folded>
              ) : null}
              {notes.length > 0 ? (
                <div className="flex flex-col gap-1 border-t border-hairline px-6 py-3 text-[12px] leading-relaxed text-muted-foreground">
                  {notes.map((note) => (
                    <p key={note}>{note}</p>
                  ))}
                </div>
              ) : null}
            </>
          )}
        </DialogBody>
        <DialogFooter className="relative bg-popover">
          {look.phase === "failed" ? (
            <Button className="ml-auto" onClick={closeFilmScan}>{t.common.close}</Button>
          ) : (
            <>
              <p className="mr-auto text-[12px] text-faint">{s.untouched}</p>
              <Button variant="ghost" onClick={closeFilmScan} disabled={adding}>
                {nothing ? t.common.close : t.common.cancel}
              </Button>
              <Button variant="primary" disabled={action === "none" || adding} onClick={() => void add()}>
                {adding ? <VantaLoader tone="mono" /> : null}
                {action === "titles" ? s.add(chosen.size) : action === "folder" ? s.onlyFolder : action === "leave" ? s.addNone : action === "said" || nothing ? t.common.save : s.choose}
              </Button>
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function OtherFolder({ disabled = false }: { disabled?: boolean }) {
  const s = useT().media.scan;
  return (
    <Button disabled={disabled} onClick={() => void pickAndScanFilms()}>
      <FolderSearch aria-hidden />
      {s.other}
    </Button>
  );
}

function Row({ group, chosen, locked, onToggle }: { group: ScanGroup; chosen: boolean; locked: boolean; onToggle: () => void }) {
  const m = useT().media;
  const s = m.scan;
  const id = useId();
  const facts = [group.year, m.page.kind[group.kind], group.kind === "series" || group.videos > 1 ? s.videos(group.videos) : null, formatSize(group.bytes)].filter((x) => x !== null).join(" · ");
  return (
    <li className="border-b border-hairline last:border-b-0 [contain-intrinsic-size:auto_62px] [content-visibility:auto]">
      <label className={cn("flex items-start gap-3 px-6 py-2.5", !locked && "cursor-pointer hover:bg-row-selected")}>
        <input type="checkbox" checked={chosen} disabled={locked} onChange={onToggle} aria-label={s.include(group.name)} aria-describedby={`${id}-facts ${id}-before`} className="mt-1 size-4 shrink-0 accent-brand-control" />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[13px] font-medium text-foreground" title={group.name}>
            {group.name}
          </span>
          <span id={`${id}-facts`} className="mt-0.5 flex min-w-0 gap-3 text-[12px] text-muted-foreground">
            <span className="shrink-0 tabular-nums">
              <Dotted text={facts} />
            </span>
            {group.folder === "" ? null : (
              <span className="numeric truncate text-[11px] leading-[18px] text-faint" title={group.folder}>
                {group.folder}
              </span>
            )}
          </span>
        </span>
        {group.unwanted ? <span id={`${id}-before`} className="mt-0.5 shrink-0 text-[12px] text-faint">{s.unwanted}</span> : null}
      </label>
    </li>
  );
}

/** One quiet line until it is asked for; opening scrolls no further than the first row. */
function Folded({ title, closed, count, ticked, open, onOpenChange, children }: { title: string; closed: string; count: number; ticked: number; open: boolean; onOpenChange: (open: boolean) => void; children: ReactNode }) {
  const s = useT().media.scan;
  const id = useId();
  const shown = useRef<HTMLDivElement>(null);
  const firstRow = {
    get current() {
      return shown.current?.querySelector("li") ?? null;
    },
  };
  return (
    <section aria-label={title} className="border-t border-hairline">
      <h3>
        <button
          type="button"
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          onClick={() => {
            if (!open) revealSoon(firstRow);
            onOpenChange(!open);
          }}
          className="flex min-h-11 w-full items-center gap-2 px-6 py-1.5 text-left text-[13px] font-medium text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
        >
          <ChevronDown className={cn("size-4 shrink-0 text-faint transition-transform duration-150", !open && "-rotate-90")} aria-hidden />
          <span>
            {open ? (
              <>
                {title} <span className="ml-1 font-normal tabular-nums text-faint">{count}</span>
              </>
            ) : (
              <span className="text-[12px] font-normal text-muted-foreground">{closed}</span>
            )}
            {ticked > 0 ? <span className="text-[12px] font-normal tabular-nums text-muted-foreground"> · {s.ticked(ticked)}</span> : null}
            <span className="ml-3 text-[12px]"> {open ? s.hide : s.show}</span>
          </span>
        </button>
      </h3>
      {open ? (
        <div id={id} ref={shown} className="reveal-in">
          {children}
        </div>
      ) : null}
    </section>
  );
}
