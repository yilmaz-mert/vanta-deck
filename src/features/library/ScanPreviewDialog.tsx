import { FilePlus2, FolderOpen, FolderSearch, LoaderCircle, SearchX } from "lucide-react";
import { useEffect, useState } from "react";
import { attempt, formatBytes, pickAndScan, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Input, Select } from "@/components/ui/input";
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
  const closeScan = useLibrary((s) => s.closeScan);
  const setAddOpen = useLibraryView((s) => s.setAddOpen);
  const [state, setState] = useState<ScanState>({ phase: "scanning" });
  const [importing, setImporting] = useState(false);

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

  const addSingleGame = () => {
    closeScan();
    setAddOpen(true);
  };

  const confirm = async () => {
    setImporting(true);
    const report = await attempt("Oyunlar eklenemedi", () =>
      ipc.library.import(
        selected.map((r) => ({ title: r.title.trim(), exePath: r.exePath, installDir: r.candidate.installDir })),
      ),
    );
    setImporting(false);
    if (!report) return;
    notify({
      tone: "success",
      title: `${report.added} oyun kütüphaneye eklendi`,
      message: report.skipped > 0 ? `${report.skipped} oyun zaten ekli olduğu ya da dosyası bulunamadığı için atlandı.` : undefined,
    });
    closeScan();
  };

  return (
    <Dialog open onOpenChange={(open) => !open && !importing && closeScan()}>
      <DialogContent
        size="lg"
        title="Tarama sonuçları"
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
              <LoaderCircle className="size-5 animate-spin text-brand" aria-hidden />
              Klasör taranıyor…
            </div>
          ) : state.phase === "error" ? (
            <p role="alert" className="mx-6 mb-6 rounded-lg border border-destructive/30 bg-destructive/10 px-4 py-3 text-[13px] text-foreground">
              Tarama tamamlanamadı: {state.message}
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
                  className="size-4 accent-brand-strong"
                />
                <label htmlFor="scan-select-all" className="flex-1">
                  <span className="numeric text-foreground">{rows.length}</span> oyun bulundu,{" "}
                  <span className="numeric text-foreground">{selected.length}</span> seçili
                  {alreadyAdded > 0 ? (
                    <>
                      , <span className="numeric text-foreground">{alreadyAdded}</span> zaten ekli
                    </>
                  ) : null}
                </label>
                <span className="w-[42%] shrink-0 text-faint">Başlatılacak dosya</span>
              </div>
              {state.stats.limitReached ? (
                <p className="border-b border-hairline bg-elevated px-6 py-2 text-[12px] text-muted-foreground">
                  Klasör çok büyük olduğu için bir kısmı taranmadı. Eksik oyunlar için daha alt bir klasör seç.
                </p>
              ) : null}
              <ul>
                {rows.map((row, index) => (
                  <ScanRow
                    key={row.candidate.installDir}
                    row={row}
                    folder={relativeTo(path, row.candidate.installDir)}
                    onChange={(patch) => updateRow(index, patch)}
                  />
                ))}
              </ul>
            </>
          )}
        </DialogBody>
        <DialogFooter>
          <p className="mr-auto text-[12px] text-faint">Oyun dosyalarına dokunulmaz; yalnızca kayıt eklenir.</p>
          <Button onClick={closeScan} disabled={importing}>
            Vazgeç
          </Button>
          <Button variant="primary" disabled={selected.length === 0 || importing} onClick={() => void confirm()}>
            {importing ? <LoaderCircle className="animate-spin" aria-hidden /> : null}
            {selected.length > 0 ? `${selected.length} oyunu ekle` : "Oyun seç"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

/** Why nothing was found, and the two ways forward. */
function EmptyScan({ stats, onAddSingle }: { stats: ScanStats; onAddSingle: () => void }) {
  const reason =
    stats.exesIgnored > 0
      ? `${stats.exesIgnored} çalıştırılabilir dosya bulundu ama hepsi kurulum, güncelleyici, çökme raporu ya da sunucu aracı olduğu için elendi.`
      : "İncelenen klasörlerde başlatılabilir bir oyun dosyası (.exe) yok.";

  return (
    <div className="flex flex-col items-center gap-2 px-6 py-12 text-center">
      <SearchX className="size-5 text-faint" aria-hidden />
      <p className="text-[14px] font-medium text-foreground">Bu klasörde oyun bulunamadı</p>
      <p className="max-w-[56ch] text-[13px] leading-relaxed text-muted-foreground">
        <span className="numeric text-foreground">{stats.foldersChecked}</span> klasör incelendi. {reason}
        {stats.limitReached ? " Klasör çok büyük olduğu için bir kısmı taranmadı; daha alt bir klasör seç." : null}
      </p>
      <p className="max-w-[56ch] text-[12px] leading-relaxed text-faint">
        Oyunların kurulu olduğu klasörü (ör. <span className="numeric">D:\Games</span> ya da Steam kütüphanen) seç veya
        oyunun .exe dosyasını doğrudan ekle.
      </p>
      <div className="mt-3 flex gap-2">
        <Button onClick={() => void pickAndScan()}>
          <FolderSearch aria-hidden />
          Başka klasör seç
        </Button>
        <Button variant="primary" onClick={onAddSingle}>
          <FilePlus2 aria-hidden />
          Tek oyun (.exe) ekle
        </Button>
      </div>
    </div>
  );
}

function ScanRow({ row, folder, onChange }: { row: Row; folder: string; onChange: (patch: Partial<Row>) => void }) {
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
        aria-label={`${row.title} ekle`}
        className="mt-2 size-4 shrink-0 accent-brand-strong"
      />
      <div className="min-w-0 flex-1">
        <Input
          aria-label="Oyun adı"
          value={row.title}
          disabled={disabled}
          onChange={(e) => onChange({ title: e.target.value })}
          className="h-8"
        />
        <p className="mt-1 flex min-w-0 items-center gap-1 text-[11px] text-faint" title={candidate.installDir}>
          <FolderOpen className="size-3 shrink-0" aria-hidden />
          <span className="sr-only">Oyun klasörü:</span>
          <span className="numeric truncate">{folder}</span>
        </p>
      </div>
      <div className="w-[42%] shrink-0">
        {disabled ? (
          <span className="inline-flex h-8 items-center rounded-md border border-hairline px-2.5 text-[12px] text-muted-foreground">
            Zaten ekli
          </span>
        ) : candidate.exeOptions.length > 1 ? (
          <Select
            aria-label={`${row.title} için başlatılacak dosya`}
            value={row.exePath}
            onChange={(e) => onChange({ exePath: e.target.value })}
            className="numeric h-8 text-[12px]"
          >
            {candidate.exeOptions.map((option, i) => (
              <option key={option.path} value={option.path}>
                {option.relative} · {formatBytes(option.sizeBytes)}
                {i === 0 ? " · önerilen" : ""}
              </option>
            ))}
          </Select>
        ) : (
          <span className="flex h-8 items-center text-[12px] text-muted-foreground">Tek seçenek</span>
        )}
        {chosen ? (
          <p className="numeric mt-1 truncate text-[11px] text-faint" title={chosen.path}>
            {chosen.relative} · {formatBytes(chosen.sizeBytes)}
          </p>
        ) : null}
      </div>
    </li>
  );
}
