import { ArrowRight, ArrowUp, ChevronRight, CloudCheck, FolderOpen, FolderSearch, Gamepad2, HardDrive, LoaderCircle, RefreshCw, TriangleAlert, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useCloud } from "@/app/cloud";
import { formatBytes, formatLastPlayed, formatPlaytime } from "@/app/library";
import { notify } from "@/app/notices";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Segmented } from "@/components/ui/segmented";
import { assetUrl, dialogs, errorMessage, events, type FolderScan, type GameStorage, ipc, type StorageScanProgress } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { cleanableBytes } from "./care";
import { breadcrumbs, crowdedSystemDrive, usedPercent } from "./disk";
import { DriveCard, mountLabel } from "./DriveBar";
import { useHub } from "./hub-store";
import { ensureSystemScan, loadDrives, loadGameStorage, useSystem } from "./system-store";

export function StorageTab() {
  useEffect(() => {
    loadDrives({ detailed: true });
    loadGameStorage();
    // The suggestion strip needs to know what the care tab could free.
    ensureSystemScan();
  }, []);

  return (
    <div className="mt-6 flex flex-col gap-4">
      <CleanupSuggestion />
      <DrivesSection />
      <div className="grid grid-cols-1 gap-3 @5xl:grid-cols-12">
        <GamesPanel className="@5xl:col-span-7" />
        <FolderPanel className="@5xl:col-span-5" />
      </div>
    </div>
  );
}

// ── Smart disk suggestion ─────────────────────────────────────────────────

/** One line: the system drive is crowded and the care center knows what could be freed. */
function CleanupSuggestion() {
  const drives = useSystem((s) => s.drives);
  const caches = useSystem((s) => s.care?.caches);
  const setTab = useHub((s) => s.setTab);

  const drive = drives ? crowdedSystemDrive(drives) : null;
  const cleanable = caches ? cleanableBytes(caches) : 0;
  if (!drive || cleanable <= 0) return null;

  return (
    <button
      type="button"
      onClick={() => setTab("care")}
      className="flex w-full items-center gap-3 rounded-xl border border-warning/40 bg-warning/[0.07] px-4 py-3 text-left text-[13px] outline-none transition-colors hover:bg-warning/[0.12] focus-visible:ring-2 focus-visible:ring-ring"
    >
      <TriangleAlert className="size-4 shrink-0 text-warning" aria-hidden />
      <span className="min-w-0 flex-1 text-muted-foreground">
        <span className="numeric font-medium text-warning">
          {mountLabel(drive.mount)} %{usedPercent(drive)} dolu
        </span>{" "}
        — Bakım Merkezi'nde <span className="numeric font-medium text-foreground">{formatBytes(cleanable)}</span> temizlenebilir alan var
      </span>
      <ArrowRight className="size-4 shrink-0 text-warning" aria-hidden />
    </button>
  );
}

// ── Drives ────────────────────────────────────────────────────────────────

function DrivesSection() {
  const drives = useSystem((s) => s.drives);
  const measuring = useSystem((s) => s.measuring);

  const remeasure = () => {
    loadDrives({ detailed: true, refresh: true });
    loadGameStorage(true);
  };

  return (
    <section aria-label="Sürücüler">
      <div className="mb-3 flex items-center gap-2.5">
        <HardDrive className="size-4 text-muted-foreground" aria-hidden />
        <h2 className="text-[13px] font-medium text-foreground">Sürücüler</h2>
        <Button size="sm" variant="ghost" className="ml-auto" disabled={measuring} onClick={remeasure}>
          {measuring ? <LoaderCircle className="animate-spin" aria-hidden /> : <RefreshCw aria-hidden />}
          {measuring ? "Ölçülüyor…" : "Yeniden ölç"}
        </Button>
      </div>
      {drives === null ? (
        <p className="text-[13px] text-muted-foreground">Sürücüler okunuyor…</p>
      ) : drives.length === 0 ? (
        <p className="text-[13px] text-muted-foreground">Sabit sürücü bulunamadı.</p>
      ) : (
        <div className={cn("grid grid-cols-1 gap-3", drives.length === 2 ? "@3xl:grid-cols-2" : drives.length > 2 && "@3xl:grid-cols-2 @5xl:grid-cols-3")}>
          {drives.map((d) => (
            <DriveCard key={d.mount} drive={d} />
          ))}
        </div>
      )}
    </section>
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

function MiniCover({ path, title }: { path: string | null; title: string }) {
  const src = assetUrl(path);
  return (
    <span className="grid h-[42px] w-7 shrink-0 place-items-center overflow-hidden rounded-[5px] border border-hairline bg-elevated">
      {src ? (
        <img src={src} alt="" width={28} height={42} loading="lazy" decoding="async" draggable={false} className="size-full object-cover" title={title} />
      ) : (
        <Gamepad2 className="size-3.5 text-faint" aria-hidden />
      )}
    </span>
  );
}

function GamesPanel({ className }: { className?: string }) {
  const games = useSystem((s) => s.games);
  const cloudGames = useCloud((s) => s.games);
  const [sort, setSort] = useState<GameSort>("smart");
  const [all, setAll] = useState(false);

  const backedUp = new Set((cloudGames ?? []).filter((g) => g.lastBackupAt !== null || g.snapshotCount > 0).map((g) => g.gameId));
  const sorted = games ? sortGames(games, sort) : [];
  const shown = all ? sorted : sorted.slice(0, SHOWN_AT_FIRST);
  const largest = Math.max(1, ...sorted.map((g) => g.sizeBytes ?? 0));
  const openFolder = (id: string) =>
    ipc.library.openFolder(id).catch((e: unknown) => notify({ tone: "error", title: "Klasör açılamadı", message: errorMessage(e) }));

  return (
    <Panel className={className}>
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
                <th className="w-[56px] px-2 pb-2 font-normal">Sürücü</th>
                <th className="w-[148px] px-2 pb-2 font-normal">Boyut</th>
                <th className="w-[44px] px-1 pb-2" aria-label="Eylem" />
              </tr>
            </thead>
            <tbody>
              {shown.map((g) => {
                const playtime = formatPlaytime(g.totalPlaytimeSecs);
                return (
                  <tr key={g.gameId} className="border-t border-hairline">
                    <td className="px-3 py-2" title={g.installDir}>
                      <div className="flex items-center gap-3">
                        <MiniCover path={g.coverPath} title={g.title} />
                        <div className="min-w-0 flex-1">
                          <p className="flex items-center gap-2">
                            <span className="truncate text-foreground">{g.title}</span>
                            {backedUp.has(g.gameId) ? (
                              <span className="inline-flex h-5 shrink-0 items-center gap-1 rounded-md border border-brand-alt/25 bg-brand-alt/[0.07] px-1.5 text-[11px] text-foreground">
                                <CloudCheck className="size-3 text-brand-alt" aria-hidden />
                                Yedekli
                              </span>
                            ) : null}
                          </p>
                          <p className="mt-0.5 truncate text-[12px] text-muted-foreground">
                            {formatLastPlayed(g.lastPlayedAt)}
                            {playtime ? (
                              <>
                                <span className="text-faint"> · </span>
                                <span className="numeric">{playtime}</span>
                              </>
                            ) : null}
                          </p>
                        </div>
                      </div>
                    </td>
                    <td className="numeric px-2 py-2 text-muted-foreground">{g.drive ? mountLabel(g.drive) : "—"}</td>
                    <td className="px-2 py-2">
                      {g.sizeBytes === null ? (
                        <span className="text-faint">klasör yok</span>
                      ) : (
                        <div className="flex items-center gap-2">
                          <span className="numeric w-[64px] shrink-0 text-foreground">{formatBytes(g.sizeBytes)}</span>
                          <span aria-hidden className="h-1.5 min-w-0 flex-1 overflow-hidden rounded-full bg-elevated">
                            <span
                              className="block h-full origin-left rounded-full bg-brand/80"
                              style={{ transform: `scaleX(${g.sizeBytes / largest})` }}
                            />
                          </span>
                        </div>
                      )}
                    </td>
                    <td className="px-1 py-1 text-right">
                      <Button size="icon" variant="ghost" aria-label={`${g.title} klasörünü aç`} title="Klasörü aç" onClick={() => void openFolder(g.gameId)}>
                        <FolderOpen aria-hidden />
                      </Button>
                    </td>
                  </tr>
                );
              })}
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

function FolderPanel({ className }: { className?: string }) {
  const drives = useSystem((s) => s.drives) ?? [];
  const [scan, setScan] = useState<FolderScan | null>(null);
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<StorageScanProgress | null>(null);
  const request = useRef(0);

  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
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
  const crumbs = scan ? breadcrumbs(scan.path) : [];

  return (
    <Panel className={className}>
      <PanelHeader
        icon={FolderSearch}
        title="Klasör analizi"
        aside={
          <Button size="sm" disabled={busy} onClick={() => void pick()}>
            Klasör seç
          </Button>
        }
      />
      <div className="px-5 pt-1 pb-5">
        <div className="flex flex-wrap items-center gap-1.5">
          {drives.map((d) => (
            <Button key={d.mount} size="sm" variant="secondary" disabled={busy} onClick={() => analyse(d.mount)} className="numeric">
              <HardDrive aria-hidden />
              {mountLabel(d.mount)}
            </Button>
          ))}
        </div>

        {busy ? (
          <div className="mt-4">
            <ScanProgressLine progress={progress} onCancel={() => void ipc.storage.cancelScan()} />
          </div>
        ) : scan === null ? (
          <p className="mt-4 max-w-[52ch] text-[13px] leading-relaxed text-muted-foreground">
            Bir sürücü ya da klasör seç; alt klasörleri boyutuna göre sıralanır ve tıklayarak içine inebilirsin. Analiz yalnızca okur: hiçbir
            dosya silinmez, bağlantılar ve junction'lar izlenmez.
          </p>
        ) : null}

        {scan !== null ? (
          <div className={cn("mt-4 transition-opacity", busy && "opacity-50")}>
            <div className="flex items-center gap-1.5">
              <Button size="icon" variant="ghost" aria-label="Üst klasör" title="Üst klasör" disabled={busy || scan.parent === null} onClick={() => scan.parent && analyse(scan.parent)}>
                <ArrowUp aria-hidden />
              </Button>
              {crumbs.length > 0 ? (
                <nav aria-label="Klasör yolu" className="min-w-0 flex-1">
                  <ol className="flex flex-wrap items-center gap-x-0.5 text-[13px] select-text">
                    {crumbs.map((c, i) => {
                      const last = i === crumbs.length - 1;
                      return (
                        <li key={c.path} className="flex min-w-0 items-center gap-0.5">
                          {i > 0 ? <ChevronRight className="size-3.5 shrink-0 text-faint" aria-hidden /> : null}
                          {last ? (
                            <span className="truncate font-medium text-foreground" aria-current="page">
                              {c.label}
                            </span>
                          ) : (
                            <button
                              type="button"
                              disabled={busy}
                              onClick={() => analyse(c.path)}
                              className="numeric truncate rounded px-1 text-muted-foreground outline-none hover:text-foreground hover:underline focus-visible:ring-2 focus-visible:ring-ring disabled:no-underline"
                            >
                              {c.label}
                            </button>
                          )}
                        </li>
                      );
                    })}
                  </ol>
                </nav>
              ) : (
                <p className="min-w-0 flex-1 truncate text-[13px] text-foreground select-text" title={scan.path}>
                  {scan.path}
                </p>
              )}
              <Button size="icon" variant="ghost" aria-label="Bu klasörü Explorer'da aç" title="Explorer'da aç" onClick={() => void open(scan.path)}>
                <FolderOpen aria-hidden />
              </Button>
            </div>
            <p className="mt-1 pl-1 text-[12px] text-muted-foreground">
              <span className="numeric text-foreground">{formatBytes(scan.totalBytes)}</span> ·{" "}
              <span className="numeric">{scan.totalFiles.toLocaleString("tr")}</span> dosya
            </p>
            {scan.cancelled ? <p className="mt-2 text-[12px] text-warning">Analiz durduruldu; boyutlar eksik olabilir.</p> : null}
            {scan.entries.length === 0 ? (
              <p className="mt-4 text-[13px] text-muted-foreground">Bu klasör boş ya da okunamadı.</p>
            ) : (
              <ul className="mt-3 flex max-h-[560px] flex-col gap-1 overflow-y-auto">
                {scan.entries.map((entry) => (
                  <li key={`${entry.path}-${entry.isDir}`} className="relative shrink-0 overflow-hidden rounded-lg">
                    <span
                      aria-hidden
                      className="absolute inset-y-0 left-0 w-full origin-left bg-brand/[0.09]"
                      style={{ transform: `scaleX(${entry.bytes / largest})` }}
                    />
                    <div className="relative flex items-center gap-2.5 px-3 py-1.5">
                      {entry.isDir ? (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => analyse(entry.path)}
                          className="min-w-0 flex-1 truncate rounded text-left text-[13px] text-foreground outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring disabled:no-underline"
                          title={`${entry.name} içine in · ${entry.files.toLocaleString("tr")} dosya`}
                        >
                          {entry.name}
                        </button>
                      ) : (
                        <span className="min-w-0 flex-1 truncate text-[13px] text-muted-foreground">{entry.name}</span>
                      )}
                      <span className="numeric w-[46px] shrink-0 text-right text-[12px] text-muted-foreground">
                        {scan.totalBytes > 0 ? `${((entry.bytes / scan.totalBytes) * 100).toFixed(1)}%` : "—"}
                      </span>
                      <span className="numeric w-[68px] shrink-0 text-right text-[13px] text-foreground">{formatBytes(entry.bytes)}</span>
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
