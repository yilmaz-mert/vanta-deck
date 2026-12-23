import { Ban, FilePlus2, FolderOpen, FolderSearch, SearchX } from "lucide-react";
import { useEffect, useState } from "react";
import { attempt, formatBytes, pickAndScan, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { errorMessage, ipc, type ScanCandidate, type ScanReport } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useLibraryView } from "./library-view";

interface Row {
  candidate: ScanCandidate;
  include: boolean;
  title: string;
  exePath: string;
}

type ScanStats = Omit<ScanReport, "candidates">;

type ScanState = { phase: "scanning" } | { phase: "error"; message: string } | { phase: "ready"; stats: ScanStats; rows: Row[] };

function toRow(candidate: ScanCandidate): Row {
  return {
    candidate,
    include: !candidate.alreadyAdded,
    title: candidate.title,
    exePath: candidate.exeOptions[0]?.path ?? "",
  };
}

/** `D:\Games\RPG\Witcher 3` under root `D:\Games` → `RPG\Witcher 3`; the full path otherwise. */
function relativeTo(root: string, path: string): string {
  const prefix = `${root.replace(/[\\/]+$/, "")}\\`.toLowerCase();
  return path.toLowerCase().startsWith(prefix) ? path.slice(prefix.length) : path;
}

/** Preview of a folder scan: nothing is added until the user confirms. */
export function ScanPreviewDialog({ path }: { path: string }) {
  const t = useT();
  const s = t.library.scan;
  const closeScan = useLibrary((s) => s.closeScan);
  const setAddOpen = useLibraryView((s) => s.setAddOpen);
  const [state, setState] = useState<ScanState>({ phase: "scanning" });
  const [importing, setImporting] = useState(false);
  /** The folder being hidden right now. */
  const [ignoring, setIgnoring] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    ipc.library
      .scan(path)
      .then(({ candidates, ...stats }) => {
        if (!cancelled) setState({ phase: "ready", stats, rows: candidates.map(toRow) });
      })
      .catch((e: unknown) => {
        if (!cancelled) setState({ phase: "error", message: errorMessage(e) });
      });
    return () => {
      cancelled = true;
    };
  }, [path]);

  const rows = state.phase === "ready" ? state.rows : [];
  const selectable = rows.filter((r) => !r.candidate.alreadyAdded);
  const selected = selectable.filter((r) => r.include && r.title.trim() !== "");
  const allSelected = selectable.length > 0 && selectable.every((r) => r.include);
  const alreadyAdded = rows.length - selectable.length;

  const updateRow = (index: number, patch: Partial<Row>) =>
    setState((s) => (s.phase === "ready" ? { ...s, rows: s.rows.map((r, i) => (i === index ? { ...r, ...patch } : r)) } : s));

  const toggleAll = () =>
    setState((s) =>
      s.phase === "ready"
        ? { ...s, rows: s.rows.map((r) => (r.candidate.alreadyAdded ? r : { ...r, include: !allSelected })) }
        : s,
    );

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

  const addSingleGame = () => {
    closeScan();
    setAddOpen(true);
  };

  const confirm = async () => {
    setImporting(true);
    const n = getT().library.scan;
    const report = await attempt(n.importFailed, () =>
      ipc.library.import(
        selected.map((r) => ({ title: r.title.trim(), exePath: r.exePath, installDir: r.candidate.installDir })),
      ),
    );
    setImporting(false);
    if (!report) return;
    notify({
      tone: "success",
      title: n.added(report.added),
      message: report.skipped > 0 ? n.skipped(report.skipped) : undefined,
    });
    closeScan();
  };

  return (
    <Dialog open onOpenChange={(open) => !open && !importing && closeScan()}>
      <DialogContent
        size="lg"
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
            <EmptyScan stats={state.stats} onAddSingle={addSingleGame} />
          ) : (
            <>
              <div className="flex items-center gap-3 border-y border-hairline px-6 py-2.5 text-[12px] text-muted-foreground">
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
                    text={s.found(rows.length)}
                    values={{
                      found: <span className="tabular-nums text-foreground">{rows.length}</span>,
                      selected: <span className="tabular-nums text-foreground">{selected.length}</span>,
                    }}
                  />
                  {alreadyAdded > 0 ? (
                    <Rich text={s.alreadyCount} values={{ count: <span className="tabular-nums text-foreground">{alreadyAdded}</span> }} />
                  ) : null}
                </label>
                <span className="w-[42%] shrink-0 text-faint">{s.exeColumn}</span>
                <span className="w-8 shrink-0" aria-hidden />
              </div>
              {state.stats.limitReached ? (
                <p className="border-b border-hairline bg-elevated px-6 py-2 text-[12px] text-muted-foreground">
                  {s.limit}
                </p>
              ) : null}
              <ul>
                {rows.map((row, index) => (
                  <ScanRow
                    key={row.candidate.installDir}
                    row={row}
                    folder={relativeTo(path, row.candidate.installDir)}
                    onChange={(patch) => updateRow(index, patch)}
                    onIgnore={() => void ignore(row)}
                    ignoring={ignoring === row.candidate.installDir}
                    locked={importing || ignoring !== null}
                  />
                ))}
              </ul>
            </>
          )}
        </DialogBody>
        <DialogFooter>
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

/** Why nothing was found, and the two ways forward. */
function EmptyScan({ stats, onAddSingle }: { stats: ScanStats; onAddSingle: () => void }) {
  const t = useT().library;
  const s = t.scan;
  const reason = stats.exesIgnored > 0 ? s.ignored(stats.exesIgnored) : s.noExe;

  return (
    <div className="flex flex-col items-center gap-2 px-6 py-12 text-center">
      <SearchX className="size-5 text-faint" aria-hidden />
      <p className="text-[15px] font-medium text-foreground">{s.noneFound}</p>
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
        <Button onClick={() => void pickAndScan()}>
          <FolderSearch aria-hidden />
          {s.otherFolder}
        </Button>
        <Button variant="primary" onClick={onAddSingle}>
          <FilePlus2 aria-hidden />
          {s.addSingle}
        </Button>
      </div>
    </div>
  );
}

function ScanRow({
  row,
  folder,
  onChange,
  onIgnore,
  ignoring,
  locked,
}: {
  row: Row;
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
        !row.include && "opacity-60",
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
