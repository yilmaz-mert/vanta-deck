import { FolderOpen, LoaderCircle, SearchX } from "lucide-react";
import { useEffect, useState } from "react";
import { attempt, formatBytes, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Input, Select } from "@/components/ui/input";
import { errorMessage, ipc, type ScanCandidate } from "@/lib/tauri";
import { cn } from "@/lib/utils";

interface Row {
  candidate: ScanCandidate;
  include: boolean;
  title: string;
  exePath: string;
}

type ScanState = { phase: "scanning" } | { phase: "error"; message: string } | { phase: "ready"; rows: Row[] };

function toRow(candidate: ScanCandidate): Row {
  return {
    candidate,
    include: !candidate.alreadyAdded,
    title: candidate.title,
    exePath: candidate.exeOptions[0]?.path ?? "",
  };
}

/** Preview of a folder scan: nothing is added until the user confirms. */
export function ScanPreviewDialog({ path }: { path: string }) {
  const closeScan = useLibrary((s) => s.closeScan);
  const [state, setState] = useState<ScanState>({ phase: "scanning" });
  const [importing, setImporting] = useState(false);

  useEffect(() => {
    let cancelled = false;
    ipc.library
      .scan(path)
      .then((candidates) => {
        if (!cancelled) setState({ phase: "ready", rows: candidates.map(toRow) });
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

  const updateRow = (index: number, patch: Partial<Row>) =>
    setState((s) => (s.phase === "ready" ? { ...s, rows: s.rows.map((r, i) => (i === index ? { ...r, ...patch } : r)) } : s));

  const toggleAll = () =>
    setState((s) =>
      s.phase === "ready"
        ? { ...s, rows: s.rows.map((r) => (r.candidate.alreadyAdded ? r : { ...r, include: !allSelected })) }
        : s,
    );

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
            <div className="flex flex-col items-center gap-2 px-6 py-14 text-center">
              <SearchX className="size-5 text-faint" aria-hidden />
              <p className="text-[14px] font-medium text-foreground">Bu klasörde oyun bulunamadı</p>
              <p className="max-w-[52ch] text-[13px] leading-relaxed text-muted-foreground">
                Oyunların bulunduğu üst klasörü seç (ör. <span className="numeric">D:\Games</span> ya da Steam
                kütüphanen). Kurulum, güncelleyici ve çökme raporu dosyaları bilerek yok sayılır.
              </p>
            </div>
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
                </label>
                <span className="w-[42%] shrink-0 text-faint">Başlatılacak dosya</span>
              </div>
              <ul>
                {rows.map((row, index) => (
                  <ScanRow key={row.candidate.installDir} row={row} onChange={(patch) => updateRow(index, patch)} />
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

function ScanRow({ row, onChange }: { row: Row; onChange: (patch: Partial<Row>) => void }) {
  const { candidate } = row;
  const id = `scan-${candidate.installDir}`;
  const disabled = candidate.alreadyAdded;

  return (
    <li
      className={cn(
        "flex items-center gap-3 border-b border-hairline px-6 py-3 last:border-b-0 [contain-intrinsic-size:auto_64px] [content-visibility:auto]",
        !row.include && "opacity-60",
      )}
    >
      <input
        type="checkbox"
        checked={row.include && !disabled}
        disabled={disabled}
        onChange={(e) => onChange({ include: e.target.checked })}
        aria-label={`${row.title} ekle`}
        className="size-4 shrink-0 accent-brand-strong"
      />
      <div className="min-w-0 flex-1">
        <Input
          id={`${id}-title`}
          aria-label="Oyun adı"
          value={row.title}
          disabled={disabled}
          onChange={(e) => onChange({ title: e.target.value })}
          className="h-8"
        />
        <p className="numeric mt-1 truncate text-[11px] text-faint" title={candidate.installDir}>
          {candidate.installDir}
        </p>
      </div>
      <div className="w-[42%] shrink-0">
        {disabled ? (
          <span className="inline-flex h-8 items-center rounded-md border border-hairline px-2.5 text-[12px] text-muted-foreground">
            Zaten kütüphanede
          </span>
        ) : (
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
        )}
      </div>
    </li>
  );
}
