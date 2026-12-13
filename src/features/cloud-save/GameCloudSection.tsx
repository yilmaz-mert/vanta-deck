import {
  CloudUpload,
  EyeOff,
  FilePlus2,
  FolderPlus,
  FolderSearch,
  HardDriveDownload,
  LoaderCircle,
  Search,
  Trash2,
} from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { backupGame, formatAgo, formatDateTime, isActivePhase, mutateCloudGame, useCloud } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { type CloudGame, type CloudGameDetail, dialogs, errorMessage, ipc, type Snapshot } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { ProgressBar, SaveStateLabel, SnapshotSlots } from "./parts";
import { type RestoreRequest, RestoreDialog } from "./RestoreDialog";

/** Live detail of one game; refetches whenever Rust reports a cloud change. */
function useCloudDetail(gameId: string) {
  const revision = useCloud((s) => s.revision);
  const [detail, setDetail] = useState<CloudGameDetail | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let cancelled = false;
    ipc.cloud
      .gameDetail(gameId)
      .then((d) => {
        if (!cancelled) {
          setDetail(d);
          setFailed(false);
        }
      })
      .catch(() => !cancelled && setFailed(true));
    return () => {
      cancelled = true;
    };
  }, [gameId, revision]);

  const apply = (game: CloudGame) => setDetail((d) => (d ? { ...d, game } : d));
  return { detail, failed, apply };
}

/**
 * The game detail's Cloud Save: a summary panel (beside "Oynama") and a
 * full-width panel with save locations and versions. Rendered inside the
 * detail view's 12-column grid.
 */
export function GameCloudSection({ gameId, running }: { gameId: string; running: boolean }) {
  const status = useCloud((s) => s.status);
  const { detail, failed, apply } = useCloudDetail(gameId);

  // An excluded (online) game shows one quiet line, connected or not.
  if (detail?.game.ignored) return <IgnoredRow gameId={gameId} onChange={apply} />;
  if (status && !status.connected && (detail || failed)) return <NotConnectedPanel game={detail?.game} onChange={apply} />;
  if (!detail || !status) {
    return (
      <Panel className="col-span-12 @3xl:col-span-5">
        <PanelHeader icon={CloudUpload} title="Cloud Save" />
        <p className="px-5 pt-2 pb-5 text-[13px] text-muted-foreground">{failed ? "Yedek bilgisi okunamadı." : "Yükleniyor…"}</p>
      </Panel>
    );
  }
  return (
    <>
      <SummaryPanel game={detail.game} snapshots={detail.snapshots} keep={status.settings.keepCount} onChange={apply} />
      <LocationsPanel game={detail.game} snapshots={detail.snapshots} running={running} onChange={apply} />
    </>
  );
}

function IgnoredRow({ gameId, onChange }: { gameId: string; onChange: (g: CloudGame) => void }) {
  const [busy, setBusy] = useState(false);
  const enable = async () => {
    setBusy(true);
    const updated = await mutateCloudGame("Yeniden etkinleştirilemedi", () => ipc.cloud.setGameIgnored(gameId, false));
    setBusy(false);
    if (updated) onChange(updated);
  };

  return (
    <Panel data-cloud-ignored className="col-span-12">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2 px-5 py-3">
        <StatusDot tone="idle" />
        <p className="min-w-0 flex-1 text-[13px] text-muted-foreground">Çevrimiçi / Bulut yedekleme dışı</p>
        <Button size="sm" variant="ghost" disabled={busy} onClick={() => void enable()}>
          Yeniden etkinleştir
        </Button>
      </div>
    </Panel>
  );
}

/** For online games: no save to back up, so leave the lists in one click. */
function IgnoreButton({ gameId, onChange }: { gameId: string; onChange: (g: CloudGame) => void }) {
  const [busy, setBusy] = useState(false);
  const ignore = async () => {
    setBusy(true);
    const updated = await mutateCloudGame("Yoksayılamadı", () => ipc.cloud.setGameIgnored(gameId, true));
    setBusy(false);
    if (updated) onChange(updated);
  };

  return (
    <Button
      size="sm"
      variant="ghost"
      disabled={busy}
      title="Yedekleme listelerinden çıkarır; istediğin zaman geri alabilirsin"
      onClick={() => void ignore()}
    >
      <EyeOff />
      Yoksay (Çevrimiçi / Kayıt Yok)
    </Button>
  );
}

function NotConnectedPanel({ game, onChange }: { game: CloudGame | undefined; onChange: (g: CloudGame) => void }) {
  const navigate = useUiStore((s) => s.navigate);
  return (
    <Panel className="col-span-12 @3xl:col-span-5">
      <PanelHeader
        icon={CloudUpload}
        title="Cloud Save"
        aside={
          <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
            <StatusDot tone="idle" />
            Bağlı değil
          </span>
        }
      />
      <div className="flex flex-1 flex-col px-5 pt-2 pb-5">
        <p className="text-[13px] leading-relaxed text-muted-foreground">
          Google Drive'ı bağladığında bu oyunun kayıtları oyun kapanınca sıkıştırılıp yedeklenir; son sürümler saklanır.
        </p>
        <div className="mt-auto flex flex-wrap gap-2 pt-4">
          <Button size="sm" onClick={() => navigate("cloud-save")}>
            <CloudUpload />
            Google Drive'ı bağla
          </Button>
          {game && game.paths.length === 0 ? <IgnoreButton gameId={game.gameId} onChange={onChange} /> : null}
        </div>
      </div>
    </Panel>
  );
}

function SummaryPanel({
  game,
  snapshots,
  keep,
  onChange,
}: {
  game: CloudGame;
  snapshots: Snapshot[];
  keep: number;
  onChange: (g: CloudGame) => void;
}) {
  const job = useCloud((s) => s.jobs[game.gameId]);
  const active = job ? isActivePhase(job.phase) : game.busy;
  const latest = snapshots[0];

  const toggleAuto = async (enabled: boolean) => {
    const updated = await mutateCloudGame("Ayar kaydedilemedi", () => ipc.cloud.setGameAuto(game.gameId, enabled));
    if (updated) onChange(updated);
  };

  return (
    <Panel className="col-span-12 @3xl:col-span-5">
      <PanelHeader icon={CloudUpload} title="Cloud Save" aside={<SaveStateLabel state={game.state} job={job} />} />
      <div className="flex flex-1 flex-col gap-4 px-5 pt-3 pb-5">
        <div className="flex items-end gap-4">
          <SnapshotSlots count={snapshots.length} keep={keep} size="lg" />
          <p className="pb-0.5 text-[12px] text-muted-foreground">
            <span className="numeric text-[15px] text-foreground">{Math.min(snapshots.length, keep)}</span>
            <span className="numeric"> / {keep}</span> sürüm Drive'da
          </p>
        </div>
        {active ? (
          <ProgressBar value={job?.progress ?? null} />
        ) : (
          <p className="text-[12px] text-muted-foreground">
            {latest ? (
              <>
                Son yedek <span className="numeric text-foreground">{formatAgo(latest.createdAt)}</span>,{" "}
                <span className="numeric">{formatBytes(latest.sizeBytes)}</span>
              </>
            ) : (
              "Henüz yedek yok"
            )}
          </p>
        )}
        {!active && game.lastError ? (
          <p role="alert" className="text-[12px] leading-relaxed text-destructive">
            {game.lastError}
          </p>
        ) : null}
        <div className="mt-auto flex flex-wrap items-center gap-x-5 gap-y-3">
          <Button
            variant="primary"
            size="sm"
            disabled={active || game.paths.length === 0}
            onClick={() => void backupGame({ gameId: game.gameId, title: game.title })}
          >
            {active ? <LoaderCircle className="animate-spin" aria-hidden /> : <CloudUpload />}
            Şimdi yedekle
          </Button>
          <label className="flex items-center gap-2.5 text-[12px] text-muted-foreground">
            <Switch checked={game.autoBackup} onCheckedChange={(v) => void toggleAuto(v)} aria-label="Oyun kapanınca otomatik yedekle" />
            Oyun kapanınca yedekle
          </label>
          {game.paths.length === 0 ? <IgnoreButton gameId={game.gameId} onChange={onChange} /> : null}
        </div>
      </div>
    </Panel>
  );
}

function LocationsPanel({
  game,
  snapshots,
  running,
  onChange,
}: {
  game: CloudGame;
  snapshots: Snapshot[];
  running: boolean;
  onChange: (g: CloudGame) => void;
}) {
  const [busy, setBusy] = useState<string | null>(null);
  const [searching, setSearching] = useState(false);
  const [restore, setRestore] = useState<RestoreRequest | null>(null);

  const mutate = async (key: string, failure: string, action: () => Promise<CloudGame>) => {
    setBusy(key);
    const updated = await mutateCloudGame(failure, action);
    setBusy(null);
    if (updated) onChange(updated);
    return updated;
  };

  const detect = async () => {
    const updated = await mutate("detect", "Kayıt konumu bulunamadı", () => ipc.cloud.detectPaths(game.gameId, null));
    if (updated?.ignored) notify({ tone: "info", title: "Çevrimiçi oyun: bulut yedekleme dışı bırakıldı" });
    else if (updated?.manifestName) notify({ tone: "success", title: `"${updated.manifestName}" kaydı kullanıldı` });
  };

  const add = async (kind: "folder" | "file") => {
    const path =
      kind === "folder" ? await dialogs.pickFolder("Kayıt klasörünü seç") : await dialogs.pickFile("Kayıt dosyasını seç");
    if (path) await mutate("add", "Konum eklenemedi", () => ipc.cloud.addPath(game.gameId, path));
  };

  const targets = game.paths.flatMap((p) => (p.resolved ? [p.resolved] : []));

  return (
    <Panel className="col-span-12">
      <PanelHeader icon={FolderSearch} title="Kayıt konumları ve sürümler" />
      <div className="grid gap-x-8 gap-y-6 px-5 pt-2 pb-5 @3xl:grid-cols-2">
        <section aria-label="Kayıt konumları" className="min-w-0">
          <p className="text-[12px] text-faint">
            {game.manifestName ? <>PCGamingWiki kaydı: <span className="text-muted-foreground">{game.manifestName}</span></> : "Konumlar"}
          </p>
          {game.paths.length === 0 ? (
            <p className="mt-2 text-[13px] leading-relaxed text-muted-foreground">
              Bu oyunun kayıt konumu henüz bilinmiyor. PCGamingWiki verisinden bulabilir ya da klasörü kendin seçebilirsin.
            </p>
          ) : (
            <ul className="mt-1.5">
              {game.paths.map((p) => (
                <li key={p.template} className="group flex items-center gap-3 border-b border-hairline py-2 last:border-b-0">
                  <StatusDot tone={p.found ? "ok" : "idle"} />
                  <div className="min-w-0 flex-1">
                    <p className="numeric truncate text-[12px] text-foreground select-text" title={p.resolved ?? p.template}>
                      {p.template}
                    </p>
                    <p className="mt-0.5 text-[12px] text-faint">
                      {p.found ? "Bulundu" : "Bu bilgisayarda yok"}
                      {p.source === "manual" ? ", elle eklendi" : null}
                    </p>
                  </div>
                  <Button
                    size="icon"
                    variant="ghost"
                    aria-label={`${p.template} konumunu kaldır`}
                    title="Konumu kaldır (dosyalara dokunulmaz)"
                    disabled={busy !== null}
                    onClick={() => void mutate("remove", "Konum kaldırılamadı", () => ipc.cloud.removePath(game.gameId, p.template))}
                    className="opacity-60 group-hover:opacity-100 focus-visible:opacity-100"
                  >
                    <Trash2 />
                  </Button>
                </li>
              ))}
            </ul>
          )}
          <div className="mt-3 flex flex-wrap gap-2">
            <Button size="sm" onClick={() => void detect()} disabled={busy !== null}>
              {busy === "detect" ? <LoaderCircle className="animate-spin" aria-hidden /> : <FolderSearch />}
              Otomatik bul
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setSearching(true)} disabled={busy !== null}>
              <Search />
              Manifestte ara
            </Button>
            <Button size="sm" variant="ghost" onClick={() => void add("folder")} disabled={busy !== null}>
              <FolderPlus />
              Klasör ekle
            </Button>
            <Button size="sm" variant="ghost" onClick={() => void add("file")} disabled={busy !== null}>
              <FilePlus2 />
              Dosya ekle
            </Button>
          </div>
        </section>

        <section aria-label="Drive'daki sürümler" className="min-w-0">
          <p className="text-[12px] text-faint">Drive'daki sürümler, en yenisi üstte</p>
          {snapshots.length === 0 ? (
            <p className="mt-2 text-[13px] leading-relaxed text-muted-foreground">
              İlk yedekten sonra sürümler burada listelenir; istediğine tek tıkla dönebilirsin.
            </p>
          ) : (
            <ul className="mt-1.5">
              {snapshots.map((s, i) => (
                <li key={s.id} className="flex items-center gap-3 border-b border-hairline py-2 last:border-b-0">
                  <span aria-hidden className={cn("h-3.5 w-1.5 shrink-0 rounded-[3px]", i === 0 ? "bg-brand-alt" : "bg-brand-alt/45")} />
                  <div className="min-w-0 flex-1">
                    <p className="numeric text-[13px] text-foreground">{formatDateTime(s.createdAt)}</p>
                    <p className="numeric mt-0.5 text-[12px] text-faint">
                      {formatBytes(s.sizeBytes)}, {s.fileCount} dosya
                    </p>
                  </div>
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={running}
                    title={running ? "Oyun çalışırken geri yükleme yapılamaz" : undefined}
                    onClick={() =>
                      setRestore({
                        gameId: game.gameId,
                        title: game.title,
                        snapshotId: s.id,
                        createdAt: s.createdAt,
                        sizeBytes: s.sizeBytes,
                        fileCount: s.fileCount,
                        targets,
                      })
                    }
                  >
                    <HardDriveDownload />
                    Geri yükle
                  </Button>
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>
      <RestoreDialog request={restore} onClose={() => setRestore(null)} />
      <ManifestSearchDialog
        open={searching}
        initialQuery={game.manifestName ?? game.title}
        onClose={() => setSearching(false)}
        onPick={async (name) => {
          const updated = await mutate("detect", "Manifest kaydı uygulanamadı", () => ipc.cloud.detectPaths(game.gameId, name));
          if (updated) setSearching(false);
        }}
      />
    </Panel>
  );
}

/** Pick the right Ludusavi entry when the automatic match is wrong or missing. */
function ManifestSearchDialog({
  open,
  initialQuery,
  onClose,
  onPick,
}: {
  open: boolean;
  initialQuery: string;
  onClose: () => void;
  onPick: (name: string) => Promise<void>;
}) {
  const [query, setQuery] = useState(initialQuery);
  const [results, setResults] = useState<string[] | null>(null);
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const search = async (e: FormEvent) => {
    e.preventDefault();
    setSearching(true);
    setError(null);
    try {
      setResults(await ipc.cloud.searchManifest(query));
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setSearching(false);
    }
  };

  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent
        size="sm"
        title="PCGamingWiki kaydını seç"
        description="Ludusavi manifestindeki oyun adlarında ara. İlk aramada manifest indirilir (yaklaşık 18 MB)."
      >
        <DialogBody className="flex flex-col gap-3">
          <form onSubmit={(e) => void search(e)} className="flex gap-2">
            <label htmlFor="manifest-query" className="sr-only">
              Oyun adı
            </label>
            <Input id="manifest-query" value={query} onChange={(e) => setQuery(e.target.value)} autoComplete="off" />
            <Button type="submit" disabled={searching || query.trim() === ""}>
              {searching ? <LoaderCircle className="animate-spin" aria-hidden /> : <Search />}
              Ara
            </Button>
          </form>
          {error ? (
            <p role="alert" className="text-[12px] text-destructive">
              {error}
            </p>
          ) : null}
          {results === null ? null : results.length === 0 ? (
            <p className="text-[13px] text-muted-foreground">Eşleşen oyun yok. Daha kısa bir ad dene.</p>
          ) : (
            <ul className="flex flex-col">
              {results.map((name) => (
                <li key={name}>
                  <button
                    type="button"
                    onClick={() => void onPick(name)}
                    className="w-full rounded-lg px-3 py-2 text-left text-[13px] text-foreground outline-none hover:bg-elevated focus-visible:ring-2 focus-visible:ring-ring"
                  >
                    {name}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </DialogBody>
      </DialogContent>
    </Dialog>
  );
}
