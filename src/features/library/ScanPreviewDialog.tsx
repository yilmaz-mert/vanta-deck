import { Ban, ChevronDown, FilePlus2, FolderOpen, FolderSearch, SearchX } from "lucide-react";
import { type ReactNode, useEffect, useId, useRef, useState } from "react";
import { attempt, formatBytes, pickAndScan, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { revealSoon } from "@/lib/reveal";
import { groupRows, markAdded, nameSome, type Placed, place, type ScanLayout, startLayout, withGames } from "@/lib/scan-groups";
import { errorMessage, ipc, type ScanCandidate, type ScanReport } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useLibraryView } from "./library-view";

interface Row extends Placed<ScanCandidate> {
  title: string;
  exePath: string;
}

type ScanStats = Omit<ScanReport, "candidates">;

type ScanState = { phase: "scanning" } | { phase: "error"; message: string } | { phase: "ready"; stats: ScanStats; rows: Row[]; layout: ScanLayout };

function toRows(candidates: ScanCandidate[], installed: boolean): Row[] {
  return place(candidates, installed).map((placed) => ({
    ...placed,
    title: placed.candidate.title,
    exePath: placed.candidate.exeOptions[0]?.path ?? "",
  }));
}

/** The rows that will be added. */
const chosen = (rows: Row[]) => rows.filter((r) => !r.candidate.alreadyAdded && r.include && r.title.trim() !== "");

/** `D:\Games\RPG\Witcher 3` under root `D:\Games` → `RPG\Witcher 3`; the full path otherwise. */
function relativeTo(root: string, path: string): string {
  const prefix = `${root.replace(/[\\/]+$/, "")}\\`.toLowerCase();
  return path.toLowerCase().startsWith(prefix) ? path.slice(prefix.length) : path;
}

/**
 * Preview of a folder scan: nothing is added until the user confirms. The games
 * are listed and ticked; what may be one and what looks like a program are a
 * line each, unticked rows behind "Show". `installed`: the folder of a game that was just installed.
 */
export function ScanPreviewDialog({ path, installed }: { path: string; installed: boolean }) {
  const t = useT();
  const s = t.library.scan;
  const closeScan = useLibrary((s) => s.closeScan);
  const setAddOpen = useLibraryView((s) => s.setAddOpen);
  const [state, setState] = useState<ScanState>({ phase: "scanning" });
  /** During the import: what the library had when it began, so that no row changes under it. */
  const [importedOver, setImportedOver] = useState<ReadonlySet<string> | null>(null);
  const importing = importedOver !== null;
  /** The folder being hidden right now. */
  const [ignoring, setIgnoring] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    ipc.library
      .scan(path)
      .then(({ candidates, ...stats }) => {
        if (cancelled) return;
        const rows = toRows(candidates, installed);
        setState({ phase: "ready", stats, rows, layout: startLayout(rows, installed) });
      })
      .catch((e: unknown) => {
        if (!cancelled) setState({ phase: "error", message: errorMessage(e) });
      });
    return () => {
      cancelled = true;
    };
  }, [path, installed]);

  // What "add a single game" put into the library meanwhile.
  const library = useLibrary((s) => s.games);
  const added = importedOver ?? new Set(library.map((g) => g.exePath.toLowerCase()));
  const rows = state.phase === "ready" ? markAdded(state.rows, added) : [];
  const looseExes = state.phase === "ready" ? state.stats.looseExes.filter((exe) => !added.has(exe.toLowerCase())) : [];
  const { games, unsure, not } = groupRows(rows);
  const selected = chosen(rows);
  const selectable = games.filter((r) => !r.candidate.alreadyAdded);
  const allSelected = selectable.length > 0 && selectable.every((r) => r.include);
  const alreadyAdded = games.length - selectable.length;
  const { unsureFirst, open } = state.phase === "ready" ? state.layout : { unsureFirst: false, open: { unsure: false, not: false } };
  /** Nothing but the game that was just installed. */
  const onlyInstalled = installed && rows.length === 1 && selectable.length === 1;
  /** For the user the same as finding nothing: the two ways forward are offered here too. */
  const noGame = !installed && rows.length > 0 && games.length === 0;
  const anyRowShown = games.length > 0 || (unsure.length > 0 && open.unsure) || (not.length > 0 && open.not);

  const updateRow = (installDir: string, patch: Partial<Row>) =>
    setState((s) => (s.phase === "ready" ? { ...s, rows: s.rows.map((r) => (r.candidate.installDir === installDir ? { ...r, ...patch } : r)) } : s));

  const toggleAll = () => setState((s) => (s.phase === "ready" ? { ...s, rows: withGames(s.rows, !allSelected) } : s));

  const setOpen = (group: keyof ScanLayout["open"], open: boolean) =>
    setState((s) => (s.phase === "ready" ? { ...s, layout: { ...s.layout, open: { ...s.layout.open, [group]: open } } } : s));

  /** "Not a game": the folder goes from this list and from every later scan. */
  const ignore = async ({ candidate, title }: Row) => {
    setIgnoring(candidate.installDir);
    const n = getT().library.ignore;
    const left = await attempt(n.failed, () => ipc.library.ignorePath(candidate.installDir));
    setIgnoring(null);
    if (!left) return;
    setState((s) =>
      s.phase === "ready"
        ? {
            ...s,
            stats: { ...s.stats, foldersHidden: s.stats.foldersHidden + 1 },
            rows: s.rows.filter((r) => r.candidate.installDir !== candidate.installDir),
          }
        : s,
    );
    notify({ tone: "info", title: n.done(title.trim() || candidate.title), message: n.undoHint });
  };

  /** With games ticked the list stays behind the window for one game: nothing the user chose is lost. */
  const addSingleGame = () => {
    if (selected.length === 0) closeScan();
    setAddOpen(true);
  };

  const confirm = async () => {
    setImportedOver(added);
    const n = getT().library.scan;
    const report = await attempt(n.importFailed, () =>
      ipc.library.import(
        selected.map((r) => ({ title: r.title.trim(), exePath: r.exePath, installDir: r.candidate.installDir })),
      ),
    );
    setImportedOver(null);
    if (!report) return;
    notify({
      tone: "success",
      title: n.added(report.added),
      message: report.skipped > 0 ? n.skipped(report.skipped) : undefined,
    });
    closeScan();
  };

  // What the user has to judge first stays readable; a game left out steps back.
  const list = (part: Row[]) => (
    <ul>
      {part.map((row) => (
        <ScanRow
          key={row.candidate.installDir}
          row={row}
          dimmed={part === games && !row.include}
          folder={relativeTo(path, row.candidate.installDir)}
          onChange={(patch) => updateRow(row.candidate.installDir, patch)}
          onIgnore={() => void ignore(row)}
          ignoring={ignoring === row.candidate.installDir}
          locked={importing || ignoring !== null}
        />
      ))}
    </ul>
  );

  const gamesPart =
    games.length > 0 ? (
      <section key="games" aria-label={s.groupGames}>
        {unsure.length + not.length > 0 ? <h3 className="px-6 pt-4 pb-1 text-[13px] font-medium text-foreground">{s.groupGames}</h3> : null}
        {list(games)}
      </section>
    ) : null;
  // One quiet line each until the user asks for it.
  const unsurePart =
    unsure.length > 0 ? (
      <FoldedGroup
        key="unsure"
        title={s.groupUnsure}
        closed={s.unsureFolders(unsure.length)}
        count={unsure.length}
        ticked={chosen(unsure).length}
        open={open.unsure}
        onOpenChange={(open) => setOpen("unsure", open)}
      >
        <p className="px-6 pb-2 text-[12px] leading-relaxed text-muted-foreground">{s.unsureHint}</p>
        {list(unsure)}
      </FoldedGroup>
    ) : null;
  const notPart =
    not.length > 0 ? (
      <FoldedGroup
        key="not"
        title={s.groupNot}
        closed={s.notGames(not.length)}
        count={not.length}
        ticked={chosen(not).length}
        open={open.not}
        onOpenChange={(open) => setOpen("not", open)}
      >
        {list(not)}
      </FoldedGroup>
    ) : null;

  return (
    <Dialog open onOpenChange={(open) => !open && !importing && closeScan()}>
      <DialogContent
        size="lg"
        resizes
        // A long list opens at once while the box still grows: it stays inside, behind the footer.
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
          {state.phase === "scanning" ? (
            <div role="status" className="flex flex-col items-center gap-3 px-6 py-16 text-[13px] text-muted-foreground">
              <VantaLoader size={20} />
              {s.scanning}
            </div>
          ) : state.phase === "error" ? (
            <p role="alert" className="mx-6 mb-6 rounded-lg border border-destructive/30 bg-destructive/10 px-4 py-3 text-[13px] text-foreground">
              {s.failed(state.message)}
            </p>
          ) : rows.length === 0 ? (
            <EmptyScan stats={{ ...state.stats, looseExes }} onAddSingle={addSingleGame} />
          ) : noGame ? (
            <>
              <EmptyScan stats={{ ...state.stats, looseExes }} seeBelow={unsure.length > 0 ? "unsure" : "programs"} chosen={selected.length > 0} locked={importing} onAddSingle={addSingleGame} />
              <div className="divide-y divide-hairline border-t border-hairline">{[unsurePart, notPart]}</div>
            </>
          ) : (
            <>
              <div className="flex items-center gap-3 border-y border-hairline px-6 py-2.5 text-[12px] text-muted-foreground">
                {onlyInstalled ? (
                  <p className="flex-1">{s.justInstalled}</p>
                ) : games.length > 0 ? (
                  <>
                    <input
                      id="scan-select-all"
                      type="checkbox"
                      checked={allSelected}
                      disabled={selectable.length === 0}
                      onChange={toggleAll}
                      className="size-4 accent-brand-control"
                    />
                    <label htmlFor="scan-select-all" className="flex-1">
                      <Rich
                        text={s.found(games.length)}
                        values={{
                          found: <span className="tabular-nums text-foreground">{games.length}</span>,
                          selected: <span className="tabular-nums text-foreground">{chosen(games).length}</span>,
                        }}
                      />
                      {alreadyAdded > 0 ? (
                        <Rich text={s.alreadyCount} values={{ count: <span className="tabular-nums text-foreground">{alreadyAdded}</span> }} />
                      ) : null}
                    </label>
                  </>
                ) : (
                  <p className="flex-1">{s.noneSure}</p>
                )}
                <span className="w-[42%] shrink-0 text-faint">{anyRowShown ? s.exeColumn : null}</span>
                <span className="w-8 shrink-0" aria-hidden />
              </div>
              {state.stats.limitReached ? (
                <p className="border-b border-hairline bg-elevated px-6 py-2 text-[12px] text-muted-foreground">
                  {s.limit}
                </p>
              ) : null}
              <div className="divide-y divide-hairline">{unsureFirst ? [unsurePart, gamesPart, notPart] : [gamesPart, unsurePart, notPart]}</div>
              {looseExes.length > 0 ? (
                <div className="flex items-center gap-4 border-t border-hairline px-6 py-3">
                  <p className="min-w-0 flex-1 text-[12px] leading-relaxed text-muted-foreground">
                    <LooseExes paths={looseExes} />
                  </p>
                  <Button size="sm" className="shrink-0" disabled={importing} onClick={addSingleGame}>
                    <FilePlus2 aria-hidden />
                    {s.addSingle}
                  </Button>
                </div>
              ) : null}
            </>
          )}
        </DialogBody>
        <DialogFooter className="relative bg-popover">
          <p className="mr-auto text-[12px] text-faint">
            {s.untouched}
            {state.phase === "ready" && state.stats.foldersHidden > 0 ? ` ${t.library.ignore.hidden(state.stats.foldersHidden)}` : null}
          </p>
          <Button variant="ghost" onClick={closeScan} disabled={importing}>
            {t.common.cancel}
          </Button>
          <Button variant="primary" disabled={selected.length === 0 || importing} onClick={() => void confirm()}>
            {importing ? <VantaLoader tone="mono" /> : null}
            {selected.length > 0 ? s.addN(selected.length) : s.pickGames}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/**
 * Candidates the user has to judge, or may look at: a title that folds them,
 * with their number and how many of them are ticked. `closed`: what the title
 * says while they are folded. The button ends before the column of "not a game"
 * buttons (also where a scroll bar moves it), and opening scrolls no further
 * than the first row: a second click never hides a folder by accident.
 */
function FoldedGroup({
  title,
  closed,
  count,
  ticked,
  open,
  onOpenChange,
  children,
}: {
  title: string;
  closed: string;
  count: number;
  ticked: number;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  children: ReactNode;
}) {
  const s = useT().library.scan;
  const id = useId();
  const shown = useRef<HTMLDivElement>(null);
  const firstRow = {
    get current() {
      return shown.current?.querySelector("li") ?? null;
    },
  };
  return (
    <section aria-label={title}>
      <h3 className="pr-18">
        <button
          type="button"
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          onClick={() => {
            if (!open) revealSoon(firstRow);
            onOpenChange(!open);
          }}
          className="flex min-h-11 w-full items-center gap-2 py-1.5 pl-6 text-left text-[13px] font-medium text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
        >
          <ChevronDown className={cn("size-4 shrink-0 text-faint transition-transform duration-150", !open && "-rotate-90")} aria-hidden />
          <span>
            {!open ? (
              <span className="text-[12px] font-normal text-muted-foreground">{closed}</span>
            ) : (
              <>
                {title} <span className="ml-1 font-normal tabular-nums text-faint">{count}</span>
              </>
            )}
            {ticked > 0 ? <span className="text-[12px] font-normal tabular-nums text-muted-foreground"> · {s.ticked(ticked)}</span> : null}
            <span className="ml-3 text-[12px] text-foreground"> {open ? s.hide : s.show}</span>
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

/** The exes no row stands for, by name; the paths on hover. */
function LooseExes({ paths }: { paths: string[] }) {
  const s = useT().library.scan;
  const { names, more } = nameSome(paths);
  return (
    <span className="break-words" title={paths.slice(0, 20).join("\n")}>
      {s.loose(paths.length, names, more)}
    </span>
  );
}

/**
 * Why nothing was found, and the two ways forward. `seeBelow`: what was found instead stands below and says why.
 * `chosen`: the user ticked some of it, so the filled button is the footer's.
 */
function EmptyScan({
  stats,
  seeBelow,
  chosen = false,
  locked = false,
  onAddSingle,
}: {
  stats: ScanStats;
  seeBelow?: "unsure" | "programs";
  chosen?: boolean;
  locked?: boolean;
  onAddSingle: () => void;
}) {
  const t = useT().library;
  const s = t.scan;
  const reason = stats.looseExes.length > 0 ? <LooseExes paths={stats.looseExes} /> : seeBelow ? null : stats.exesIgnored > 0 ? s.ignored(stats.exesIgnored) : s.noExe;

  return (
    <div className="flex flex-col items-center gap-2 px-6 py-12 text-center">
      <SearchX className="size-5 text-faint" aria-hidden />
      <p className="text-[15px] font-medium text-foreground">{seeBelow === "unsure" ? s.noneSure : s.noneFound}</p>
      <p className="max-w-[56ch] text-[13px] leading-relaxed text-muted-foreground">
        <Rich text={s.checked(stats.foldersChecked)} values={{ count: <span className="tabular-nums text-foreground">{stats.foldersChecked}</span> }} />{" "}
        {reason}
        {stats.limitReached ? s.limitShort : null}
      </p>
      {stats.foldersHidden > 0 ? <p className="text-[12px] text-faint">{t.ignore.hidden(stats.foldersHidden)}</p> : null}
      <p className="max-w-[56ch] text-[12px] leading-relaxed text-faint">
        <Rich text={s.advice} values={{ example: <span className="numeric">D:\Games</span> }} />
      </p>
      <div className="mt-3 flex gap-2">
        <Button disabled={locked} onClick={() => void pickAndScan()}>
          <FolderSearch aria-hidden />
          {s.otherFolder}
        </Button>
        {/* As wide with a border as without one: ticking a row moves nothing. */}
        <Button variant={chosen ? "secondary" : "primary"} className={chosen ? undefined : "border border-transparent"} disabled={locked} onClick={onAddSingle}>
          <FilePlus2 aria-hidden />
          {s.addSingle}
        </Button>
      </div>
    </div>
  );
}

function ScanRow({
  row,
  dimmed,
  folder,
  onChange,
  onIgnore,
  ignoring,
  locked,
}: {
  row: Row;
  dimmed: boolean;
  folder: string;
  onChange: (patch: Partial<Row>) => void;
  onIgnore: () => void;
  ignoring: boolean;
  locked: boolean;
}) {
  const t = useT().library;
  const s = t.scan;
  const { candidate } = row;
  const disabled = candidate.alreadyAdded;
  const chosen = candidate.exeOptions.find((o) => o.path === row.exePath) ?? candidate.exeOptions[0];

  return (
    <li
      className={cn(
        "flex items-start gap-3 border-b border-hairline px-6 py-3 last:border-b-0 [contain-intrinsic-size:auto_76px] [content-visibility:auto]",
        dimmed && "opacity-60",
      )}
    >
      <input
        type="checkbox"
        checked={row.include && !disabled}
        disabled={disabled}
        onChange={(e) => onChange({ include: e.target.checked })}
        aria-label={s.include(row.title)}
        className="mt-2 size-4 shrink-0 accent-brand-control"
      />
      <div className="min-w-0 flex-1">
        <Input
          aria-label={s.name}
          value={row.title}
          disabled={disabled}
          onChange={(e) => onChange({ title: e.target.value })}
          className="h-8"
        />
        <p className="mt-1 flex min-w-0 items-center gap-1 text-[11px] text-faint" title={candidate.installDir}>
          <FolderOpen className="size-3 shrink-0" aria-hidden />
          <span className="sr-only">{s.folder}</span>
          <span className="numeric truncate">{folder}</span>
        </p>
      </div>
      <div className="w-[42%] shrink-0">
        {disabled ? (
          <span className="inline-flex h-8 items-center rounded-md border border-hairline px-2.5 text-[12px] text-muted-foreground">
            {s.already}
          </span>
        ) : candidate.exeOptions.length > 1 ? (
          <Select
            aria-label={s.exeFor(row.title)}
            value={row.exePath}
            onValueChange={(v) => onChange({ exePath: v })}
            className="numeric h-8 text-[12px]"
            options={candidate.exeOptions.map((option, i) => ({
              value: option.path,
              label: `${option.relative} · ${formatBytes(option.sizeBytes)}${i === 0 ? s.recommended : ""}`,
            }))}
          />
        ) : (
          <span className="flex h-8 items-center text-[12px] text-muted-foreground">{s.single}</span>
        )}
        {chosen ? (
          <p className="numeric mt-1 truncate text-[11px] text-faint" title={chosen.path}>
            {chosen.relative} · {formatBytes(chosen.sizeBytes)}
          </p>
        ) : null}
      </div>
      {/* A game of the library is taken out on its own page, with its history in view. */}
      <div className="size-8 shrink-0">
        {disabled ? null : (
          <Button size="icon" variant="ghost" disabled={locked} aria-label={t.ignore.actionOf(row.title)} title={t.ignore.actionHint} onClick={onIgnore}>
            {ignoring ? <VantaLoader tone="mono" /> : <Ban aria-hidden />}
          </Button>
        )}
      </div>
    </li>
  );
}
