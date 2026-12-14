import { ArrowUp, FolderOpen, FolderSearch, Gamepad2, HardDrive, LoaderCircle, RefreshCw, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { formatBytes, formatLastPlayed, formatPlaytime } from "@/app/library";
import { notify } from "@/app/notices";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Segmented } from "@/components/ui/segmented";
import { dialogs, type Drive, errorMessage, events, type FolderScan, type GameStorage, ipc, type StorageScanProgress } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { DriveBar, mountLabel } from "./DriveBar";

export function StorageTab() {
  return (
    <div className="mt-6 flex flex-col gap-3">
      <DrivesPanel />
      <GamesPanel />
      <FolderPanel />
    </div>
  );
}

// ── Drives ────────────────────────────────────────────────────────────────

function DrivesPanel() {
  const [drives, setDrives] = useState<Drive[] | null>(null);
  const [measuring, setMeasuring] = useState(true);
  const request = useRef(0);

  const load = (refresh: boolean) => {
    const id = ++request.current;
    setMeasuring(true);
    // Totals come at once; what fills each drive follows once the folders are measured.
    if (!refresh) {
      ipc.storage
        .drives(false)
        .then((d) => {
          if (id === request.current) setDrives((current) => current ?? d);
        })
        .catch(() => {});
    }
    ipc.storage
      .drives(true, refresh)
      .then((d) => {
        if (id === request.current) setDrives(d);
      })
      .catch((e: unknown) => notify({ tone: "error", title: "Sürücüler okunamadı", message: errorMessage(e) }))
      .finally(() => {
        if (id === request.current) setMeasuring(false);
      });
  };

  useEffect(() => {
    load(false);
    return () => {
      request.current += 1;
    };
  }, []);

  return (
    <Panel>
      <PanelHeader
        icon={HardDrive}
        title="Sürücüler"
        aside={
          <Button size="sm" variant="ghost" disabled={measuring} onClick={() => load(true)}>
            {measuring ? <LoaderCircle className="animate-spin" aria-hidden /> : <RefreshCw aria-hidden />}
            {measuring ? "Ölçülüyor…" : "Yeniden ölç"}
          </Button>
        }
      />
      <div className="flex flex-col gap-5 px-5 pt-3 pb-5">
        {drives === null ? (
          <p className="text-[13px] text-muted-foreground">Sürücüler okunuyor…</p>
        ) : drives.length === 0 ? (
          <p className="text-[13px] text-muted-foreground">Sabit sürücü bulunamadı.</p>
        ) : (
          drives.map((d) => <DriveBar key={d.mount} drive={d} />)
        )}
      </div>
    </Panel>
  );
}

// ── Games by size × last played ───────────────────────────────────────────

type GameSort = "smart" | "size" | "played";
const GAME_SORTS: Record<GameSort, string> = { smart: "Büyük ve unutulmuş", size: "Boyut", played: "Son oynanma" };
const SHOWN_AT_FIRST = 10;

function sortGames(games: GameStorage[], sort: GameSort): GameStorage[] {
  if (sort === "smart") return games; // Rust ranks size × idle time
  const copy = [...games];
  if (sort === "size") copy.sort((a, b) => (b.sizeBytes ?? -1) - (a.sizeBytes ?? -1));
  else copy.sort((a, b) => (a.lastPlayedAt ?? 0) - (b.lastPlayedAt ?? 0));
  return copy;
}

function GamesPanel() {
  const [games, setGames] = useState<GameStorage[] | null>(null);
  const [sort, setSort] = useState<GameSort>("smart");
  const [all, setAll] = useState(false);

  useEffect(() => {
    let cancelled = false;
    ipc.storage
      .games()
      .then((g) => {
        if (!cancelled) setGames(g);
      })
      .catch((e: unknown) => {
        if (!cancelled) notify({ tone: "error", title: "Oyun boyutları okunamadı", message: errorMessage(e) });
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const sorted = games ? sortGames(games, sort) : [];
  const shown = all ? sorted : sorted.slice(0, SHOWN_AT_FIRST);
  const largest = Math.max(1, ...sorted.map((g) => g.sizeBytes ?? 0));
  const openFolder = (id: string) =>
    ipc.library.openFolder(id).catch((e: unknown) => notify({ tone: "error", title: "Klasör açılamadı", message: errorMessage(e) }));

  return (
    <Panel>
      <PanelHeader
        icon={Gamepad2}
        title="Oyunların kapladığı alan"
        aside={<Segmented label="Sıralama" options={GAME_SORTS} value={sort} onChange={setSort} />}
      />
      {games === null ? (
        <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">Oyun klasörleri ölçülüyor…</p>
      ) : games.length === 0 ? (
        <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">Kütüphanede oyun yok.</p>
      ) : (
        <div className="px-2 pt-2 pb-3">
          <table className="w-full table-fixed text-[13px]">
            <thead>
              <tr className="text-left text-[12px] text-faint">
                <th className="px-3 pb-2 font-normal">Oyun</th>
                <th className="w-[72px] px-3 pb-2 font-normal">Sürücü</th>
                <th className="w-[200px] px-3 pb-2 font-normal">Boyut</th>
                <th className="hidden w-[130px] px-3 pb-2 font-normal @3xl:table-cell">Son oynanma</th>
                <th className="hidden w-[110px] px-3 pb-2 font-normal @3xl:table-cell">Toplam süre</th>
                <th className="w-[52px] px-3 pb-2" aria-label="Eylem" />
              </tr>
            </thead>
            <tbody>
              {shown.map((g) => (
                <tr key={g.gameId} className="group border-t border-hairline">
                  <td className="truncate px-3 py-2 text-foreground" title={g.installDir}>
                    {g.title}
                  </td>
                  <td className="numeric px-3 py-2 text-muted-foreground">{g.drive ? mountLabel(g.drive) : "—"}</td>
                  <td className="px-3 py-2">
                    {g.sizeBytes === null ? (
                      <span className="text-faint">klasör yok</span>
                    ) : (
                      <div className="flex items-center gap-2.5">
                        <span className="numeric w-[68px] shrink-0 text-foreground">{formatBytes(g.sizeBytes)}</span>
                        <span aria-hidden className="h-1.5 min-w-0 flex-1 overflow-hidden rounded-full bg-elevated">
                          <span
                            className="block h-full origin-left rounded-full bg-brand/80"
                            style={{ transform: `scaleX(${g.sizeBytes / largest})` }}
                          />
                        </span>
                      </div>
                    )}
                  </td>
                  <td className="hidden px-3 py-2 text-muted-foreground @3xl:table-cell">{formatLastPlayed(g.lastPlayedAt)}</td>
                  <td className="numeric hidden px-3 py-2 text-muted-foreground @3xl:table-cell">{formatPlaytime(g.totalPlaytimeSecs) ?? "—"}</td>
                  <td className="px-2 py-1 text-right">
                    <Button size="icon" variant="ghost" aria-label={`${g.title} klasörünü aç`} title="Klasörü aç" onClick={() => void openFolder(g.gameId)}>
                      <FolderOpen aria-hidden />
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {sorted.length > SHOWN_AT_FIRST ? (
            <div className="mt-2 flex justify-center">
              <Button size="sm" variant="ghost" onClick={() => setAll((v) => !v)}>
                {all ? "Daha az göster" : `Tümünü göster (${sorted.length})`}
              </Button>
            </div>
          ) : null}
        </div>
      )}
    </Panel>
  );
}

// ── Folder analyser ───────────────────────────────────────────────────────

function FolderPanel() {
  const [drives, setDrives] = useState<Drive[]>([]);
  const [scan, setScan] = useState<FolderScan | null>(null);
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<StorageScanProgress | null>(null);
  const request = useRef(0);

  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    ipc.storage
      .drives(false)
      .then((d) => {
        if (!gone) setDrives(d);
      })
      .catch(() => {});
    void events
      .onStorageScanProgress((p) => setProgress(p))
      .then((unlisten) => {
        if (gone) unlisten();
        else off = unlisten;
      });
    return () => {
      gone = true;
      off?.();
      request.current += 1;
      void ipc.storage.cancelScan().catch(() => {});
    };
  }, []);

  const analyse = (path: string) => {
    const id = ++request.current;
    setBusy(true);
    setProgress(null);
    ipc.storage
      .scanFolder(path)
      .then((result) => {
        if (id === request.current) setScan(result);
      })
      .catch((e: unknown) => {
        if (id === request.current) notify({ tone: "error", title: "Klasör analiz edilemedi", message: errorMessage(e) });
      })
      .finally(() => {
        if (id === request.current) setBusy(false);
      });
  };

  const pick = async () => {
    const path = await dialogs.pickFolder("Analiz edilecek klasörü seç");
    if (path) analyse(path);
  };

  const open = (path: string) =>
    ipc.storage.openFolder(path).catch((e: unknown) => notify({ tone: "error", title: "Klasör açılamadı", message: errorMessage(e) }));

  const largest = Math.max(1, ...(scan?.entries.map((e) => e.bytes) ?? [0]));

  return (
    <Panel>
      <PanelHeader
        icon={FolderSearch}
        title="Klasör analizi"
        aside={
          <div className="flex flex-wrap items-center justify-end gap-1.5">
            {drives.map((d) => (
              <Button key={d.mount} size="sm" variant="ghost" disabled={busy} onClick={() => analyse(d.mount)} className="numeric">
                {mountLabel(d.mount)}
              </Button>
            ))}
            <Button size="sm" disabled={busy} onClick={() => void pick()}>
              Klasör seç
            </Button>
          </div>
        }
      />
      <div className="px-5 pt-2 pb-5">
        {busy ? (
          <ScanProgressLine progress={progress} onCancel={() => void ipc.storage.cancelScan()} />
        ) : scan === null ? (
          <p className="max-w-[64ch] text-[13px] leading-relaxed text-muted-foreground">
            Bir sürücü ya da klasör seç; alt klasörleri boyutuna göre sıralanır ve tıklayarak içine inebilirsin. Analiz yalnızca okur: hiçbir
            dosya silinmez, bağlantılar ve junction'lar izlenmez.
          </p>
        ) : null}

        {scan !== null ? (
          <div className={cn("transition-opacity", busy && "opacity-50")}>
            <div className="mt-1 flex flex-wrap items-center gap-2">
              <Button size="sm" variant="ghost" disabled={busy || scan.parent === null} onClick={() => scan.parent && analyse(scan.parent)}>
                <ArrowUp aria-hidden />
                Üst klasör
              </Button>
              <p className="min-w-0 flex-1 truncate text-[13px] text-foreground select-text" title={scan.path}>
                {scan.path}
              </p>
              <span className="shrink-0 text-[12px] text-muted-foreground">
                <span className="numeric text-foreground">{formatBytes(scan.totalBytes)}</span> ·{" "}
                <span className="numeric">{scan.totalFiles.toLocaleString("tr")}</span> dosya
              </span>
              <Button size="icon" variant="ghost" aria-label="Bu klasörü Explorer'da aç" title="Explorer'da aç" onClick={() => void open(scan.path)}>
                <FolderOpen aria-hidden />
              </Button>
            </div>
            {scan.cancelled ? <p className="mt-2 text-[12px] text-warning">Analiz durduruldu; boyutlar eksik olabilir.</p> : null}
            {scan.entries.length === 0 ? (
              <p className="mt-4 text-[13px] text-muted-foreground">Bu klasör boş ya da okunamadı.</p>
            ) : (
              <ul className="mt-3 flex flex-col gap-1">
                {scan.entries.map((entry) => (
                  <li key={`${entry.path}-${entry.isDir}`} className="relative overflow-hidden rounded-lg">
                    <span
                      aria-hidden
                      className="absolute inset-y-0 left-0 w-full origin-left bg-brand/[0.09]"
                      style={{ transform: `scaleX(${entry.bytes / largest})` }}
                    />
                    <div className="relative flex items-center gap-3 px-3 py-1.5">
                      {entry.isDir ? (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => analyse(entry.path)}
                          className="min-w-0 flex-1 truncate rounded text-left text-[13px] text-foreground outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring disabled:no-underline"
                          title={`${entry.name} içine in`}
                        >
                          {entry.name}
                        </button>
                      ) : (
                        <span className="min-w-0 flex-1 truncate text-[13px] text-muted-foreground">{entry.name}</span>
                      )}
                      <span className="numeric hidden w-[90px] shrink-0 text-right text-[12px] text-faint @2xl:inline">
                        {entry.files.toLocaleString("tr")} dosya
                      </span>
                      <span className="numeric w-[52px] shrink-0 text-right text-[12px] text-muted-foreground">
                        {scan.totalBytes > 0 ? `${((entry.bytes / scan.totalBytes) * 100).toFixed(1)}%` : "—"}
                      </span>
                      <span className="numeric w-[76px] shrink-0 text-right text-[13px] text-foreground">{formatBytes(entry.bytes)}</span>
                      {entry.isDir ? (
                        <Button size="icon" variant="ghost" aria-label={`${entry.name} klasörünü Explorer'da aç`} title="Explorer'da aç" className="size-7" onClick={() => void open(entry.path)}>
                          <FolderOpen aria-hidden />
                        </Button>
                      ) : (
                        <span className="size-7 shrink-0" />
                      )}
                    </div>
                  </li>
                ))}
              </ul>
            )}
            {scan.more > 0 || scan.skipped > 0 ? (
              <p className="mt-3 text-[12px] text-faint">
                {scan.more > 0 ? `${scan.more} küçük öğe listede yok (boyutları toplama dahil). ` : ""}
                {scan.skipped > 0 ? `${scan.skipped} öğe atlandı (erişim izni yok ya da bağlantı).` : ""}
              </p>
            ) : null}
          </div>
        ) : null}
      </div>
    </Panel>
  );
}

function ScanProgressLine({ progress, onCancel }: { progress: StorageScanProgress | null; onCancel: () => void }) {
  const ratio = progress && progress.total > 0 ? progress.done / progress.total : 0;
  return (
    <div className="flex items-center gap-3" aria-live="polite">
      <LoaderCircle className="size-4 shrink-0 animate-spin text-brand" aria-hidden />
      <div className="min-w-0 flex-1">
        <div className="flex items-baseline gap-2 text-[12px] text-muted-foreground">
          <span className="truncate">{progress ? progress.current : "Klasörler listeleniyor…"}</span>
          {progress ? (
            <span className="numeric ml-auto shrink-0">
              {progress.done}/{progress.total}
            </span>
          ) : null}
        </div>
        <div className="mt-1.5 h-1 overflow-hidden rounded-full bg-elevated">
          <div className="h-full origin-left rounded-full bg-brand transition-transform duration-150" style={{ transform: `scaleX(${ratio})` }} />
        </div>
      </div>
      <Button size="sm" variant="ghost" onClick={onCancel}>
        <X aria-hidden />
        Durdur
      </Button>
    </div>
  );
}
