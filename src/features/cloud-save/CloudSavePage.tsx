import { ChevronDown, CloudDownload, CloudUpload, EyeOff, Undo2, FolderSearch, HardDriveDownload, History, LoaderCircle, Settings2, Unlink } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import {
  backupAll,
  backupGame,
  formatAgo,
  formatDateTime,
  isActivePhase,
  loadCloudGames,
  mutateCloudGame,
  scanRemote,
  useCloud,
} from "@/app/cloud";
import { formatBytes, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { GameCover } from "@/components/game/GameCover";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { Select } from "@/components/ui/input";
import { PageHeader } from "@/components/ui/page-header";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { type CloudGame, ipc, type UnmatchedBackup } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { ArchivesPanel } from "./ArchivesPanel";
import { ConnectGuide } from "./ConnectGuide";
import { CELL, ProgressBar, ROW_GRID, SaveStateLabel, SnapshotSlots } from "./parts";
import { type RestoreRequest, RestoreDialog } from "./RestoreDialog";

export function CloudSavePage() {
  const status = useCloud((s) => s.status);
  const load = useCloud((s) => s.load);

  useEffect(() => {
    loadCloudGames();
  }, []);

  if (load === "offline") {
    return (
      <>
        <Header />
        <EmptyState
          className="mt-7"
          icon={CloudUpload}
          title="Cloud Save masaüstü uygulamasında çalışır"
          description="Bu önizleme tarayıcıda açıldı; Google Drive bağlantısı yalnızca Vanta Deck içinde kurulabilir."
        />
      </>
    );
  }
  if (!status) return <Header />;
  if (!status.connected) {
    return (
      <>
        <Header />
        <ConnectGuide />
        <ArchivesPanel />
      </>
    );
  }
  return (
    <>
      <Header actions={<HeaderActions />} />
      <AccountStrip />
      <GamesPanel />
      <ArchivesPanel />
      <UnmatchedPanel />
      <IgnoredPanel />
    </>
  );
}

function Header({ actions }: { actions?: ReactNode }) {
  return (
    <PageHeader
      title="Cloud Save"
      description="Oyun kayıtlarını Google Drive'a sıkıştırılmış ve sürümlü olarak yedekler; oyun kapanınca kendiliğinden."
      actions={actions}
    />
  );
}

function HeaderActions() {
  const [running, setRunning] = useState<"all" | "scan" | null>(null);
  const run = async (kind: "all" | "scan") => {
    setRunning(kind);
    await (kind === "all" ? backupAll() : scanRemote());
    setRunning(null);
  };
  return (
    <>
      <Button onClick={() => void run("scan")} disabled={running !== null}>
        {running === "scan" ? <LoaderCircle className="animate-spin" aria-hidden /> : <CloudDownload />}
        Buluttan tara
      </Button>
      <Button variant="primary" onClick={() => void run("all")} disabled={running !== null}>
        {running === "all" ? <LoaderCircle className="animate-spin" aria-hidden /> : <CloudUpload />}
        Tümünü yedekle
      </Button>
    </>
  );
}

function AccountStrip() {
  const status = useCloud((s) => s.status);
  const openSettings = useUiStore((s) => s.openSettings);
  if (!status) return null;
  const { settings } = status;
  return (
    <Panel className="mt-7 flex-row flex-wrap items-center gap-x-10 gap-y-4 px-5 py-4">
      <Fact term="Hesap">
        <span className="flex items-center gap-2">
          <StatusDot tone="ok" />
          <span className="truncate">{status.accountEmail}</span>
        </span>
      </Fact>
      <Fact term="Son yedekleme">
        <span className="numeric">{formatAgo(status.lastSyncAt)}</span>
      </Fact>
      <Fact term="Oyun kapanınca">
        {settings.autoBackup ? (
          <>
            <span className="numeric">{settings.backupDelaySecs}</span> sn sonra yedekle
          </>
        ) : (
          "Otomatik yedekleme kapalı"
        )}
      </Fact>
      <Fact term="Saklanan sürüm">
        <span className="numeric">{settings.keepCount}</span> oyun başına
      </Fact>
      <Button variant="ghost" size="sm" className="ml-auto" onClick={() => openSettings("cloud")}>
        <Settings2 />
        Ayarlar
      </Button>
    </Panel>
  );
}

function Fact({ term, children }: { term: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <p className="text-[12px] text-faint">{term}</p>
      <p className="mt-1 text-[13px] text-foreground">{children}</p>
    </div>
  );
}

// ── Games ─────────────────────────────────────────────────────────────────

function GamesPanel() {
  const games = useCloud((s) => s.games);
  const libraryCount = useLibrary((s) => s.games.length);
  const navigate = useUiStore((s) => s.navigate);

  if (games === null) return null;
  if (libraryCount === 0) {
    return (
      <EmptyState
        className="mt-3"
        icon={History}
        title="Yedeklenecek oyun yok"
        description="Kütüphaneye oyun eklediğinde kayıt konumları PCGamingWiki verisinden bulunur ve burada listelenir."
      >
        <Button className="mt-5" onClick={() => navigate("library")}>
          Kütüphaneyi aç
        </Button>
      </EmptyState>
    );
  }

  const followed = games.filter((g) => !g.ignored);
  const located = followed.filter((g) => g.paths.length > 0);
  const unlocated = followed.filter((g) => g.paths.length === 0);
  return (
    <>
      <Panel className="mt-3">
        <PanelHeader
          icon={CloudUpload}
          title="Yedeklenen oyunlar"
          aside={
            <span className="text-[12px] text-muted-foreground">
              <span className="numeric text-foreground">{located.length}</span> oyunun kayıt konumu biliniyor
            </span>
          }
        />
        {located.length === 0 ? (
          <p className="max-w-[68ch] px-5 pt-1 pb-5 text-[13px] leading-relaxed text-muted-foreground">
            Henüz hiçbir oyunun kayıt konumu yok. Aşağıdaki listeden "Konum bul" ile PCGamingWiki verisini kullanabilir ya da oyun
            detayından klasörü elle ekleyebilirsin.
          </p>
        ) : (
          <ul className="px-3 pb-3">
            {located.map((g) => (
              <GameRow key={g.gameId} game={g} />
            ))}
          </ul>
        )}
      </Panel>
      {unlocated.length > 0 ? <UnlocatedPanel games={unlocated} /> : null}
    </>
  );
}

const MAX_SLOTS = 12;

function GameRow({ game }: { game: CloudGame }) {
  const cover = useLibrary((s) => s.games.find((g) => g.id === game.gameId));
  const job = useCloud((s) => s.jobs[game.gameId]);
  const keep = useCloud((s) => s.status?.settings.keepCount ?? 5);
  const openGame = useUiStore((s) => s.openGame);
  const active = job ? isActivePhase(job.phase) : game.busy;
  const canBackup = !active && game.state !== "noFiles";

  return (
    <li className={cn(ROW_GRID, "rounded-xl px-2 py-2.5 hover:bg-elevated")}>
      <button
        type="button"
        onClick={() => openGame(game.gameId)}
        className={cn(CELL.name, "flex items-center gap-3 rounded-lg text-left outline-none focus-visible:ring-2 focus-visible:ring-ring")}
      >
        {cover ? <GameCover game={cover} className="w-9 shrink-0 rounded-md border border-hairline" /> : null}
        <span className="min-w-0">
          <span className="block truncate text-[13px] font-medium text-foreground">{game.title}</span>
          <span className="mt-0.5 block truncate text-[12px] text-muted-foreground">
            {game.localFiles > 0 ? (
              <>
                <span className="numeric">{game.localFiles}</span> dosya, <span className="numeric">{formatBytes(game.localBytes)}</span>
              </>
            ) : (
              "Bu bilgisayarda kayıt dosyası yok"
            )}
          </span>
        </span>
      </button>
      <div className={CELL.status}>
        <SaveStateLabel state={game.state} job={job} />
        {active ? <ProgressBar value={job?.progress ?? null} /> : null}
        {!active && game.lastError ? (
          <span className="truncate text-[12px] text-destructive" title={game.lastError}>
            {game.lastError}
          </span>
        ) : null}
      </div>
      <div className={CELL.versions}>
        {/* Past a dozen the slots no longer fit the column. */}
        {keep <= MAX_SLOTS ? (
          <SnapshotSlots count={game.snapshotCount} keep={keep} />
        ) : (
          <span className="numeric text-[12px] text-muted-foreground">
            {Math.min(game.snapshotCount, keep)} / {keep} sürüm
          </span>
        )}
        <span className="numeric text-[12px] text-faint">{game.lastBackupAt ? formatAgo(game.lastBackupAt) : "Yedek yok"}</span>
      </div>
      <Button
        size="sm"
        className={CELL.action}
        disabled={!canBackup}
        aria-label={`${game.title} yedekle`}
        onClick={() => void backupGame({ gameId: game.gameId, title: game.title })}
      >
        {active ? <LoaderCircle className="animate-spin" aria-hidden /> : <CloudUpload />}
        Yedekle
      </Button>
    </li>
  );
}

function UnlocatedPanel({ games }: { games: CloudGame[] }) {
  const [finding, setFinding] = useState<string | null>(null);
  const find = async (game: CloudGame) => {
    setFinding(game.gameId);
    const updated = await mutateCloudGame(`${game.title} için kayıt konumu bulunamadı`, () =>
      ipc.cloud.detectPaths(game.gameId, null),
    );
    if (updated?.ignored) notify({ tone: "info", title: `${game.title}: çevrimiçi oyun, yedekleme dışı bırakıldı` });
    setFinding(null);
  };
  const openGame = useUiStore((s) => s.openGame);
  return (
    <Panel className="mt-3">
      <PanelHeader
        icon={FolderSearch}
        title="Kayıt konumu bilinmeyen oyunlar"
        aside={<span className="numeric text-[12px] text-muted-foreground">{games.length}</span>}
      />
      <p className="max-w-[72ch] px-5 pt-1 text-[13px] leading-relaxed text-muted-foreground">
        Konum PCGamingWiki verisinde (Ludusavi manifesti) oyun adıyla ya da kurulum klasörünün adıyla aranır. Bulunamazsa oyun
        detayından klasörü elle ekle.
      </p>
      <ul className="px-5 pt-2 pb-3">
        {games.map((g) => (
          <li key={g.gameId} className="flex items-center gap-3 border-b border-hairline py-2.5 last:border-b-0">
            <span className="min-w-0 flex-1 truncate text-[13px] text-foreground">{g.title}</span>
            <Button
              size="sm"
              variant="ghost"
              title="Online ya da kayıt tutmayan oyunlar için: listeden çıkarır, yedeklemez"
              onClick={() => void setIgnored(g, true)}
            >
              <EyeOff />
              Yoksay
            </Button>
            <Button size="sm" variant="ghost" onClick={() => openGame(g.gameId)}>
              Elle ekle
            </Button>
            <Button size="sm" onClick={() => void find(g)} disabled={finding !== null}>
              {finding === g.gameId ? <LoaderCircle className="animate-spin" aria-hidden /> : <FolderSearch />}
              Konum bul
            </Button>
          </li>
        ))}
      </ul>
    </Panel>
  );
}

function setIgnored(game: CloudGame, ignored: boolean) {
  return mutateCloudGame(`${game.title} güncellenemedi`, () => ipc.cloud.setGameIgnored(game.gameId, ignored));
}

/** Ignored games, collapsed at the bottom of the page. */
function IgnoredPanel() {
  const games = useCloud((s) => s.games);
  const ignored = games?.filter((g) => g.ignored) ?? [];
  if (ignored.length === 0) return null;
  return (
    <Panel className="mt-3">
      <details className="group">
        <summary className="flex cursor-pointer list-none items-center gap-2 rounded-xl px-5 py-4 text-[13px] font-medium text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring">
          <ChevronDown className="size-4 text-faint transition-transform group-open:rotate-180" aria-hidden />
          Yoksayılan oyunlar (<span className="numeric">{ignored.length}</span>)
        </summary>
        <ul className="px-5 pb-3">
          {ignored.map((g) => (
            <li key={g.gameId} className="flex items-center gap-3 border-b border-hairline py-2.5 last:border-b-0">
              <span className="min-w-0 flex-1 truncate text-[13px] text-muted-foreground">{g.title}</span>
              <Button size="sm" variant="ghost" onClick={() => void setIgnored(g, false)}>
                <Undo2 />
                Geri al
              </Button>
            </li>
          ))}
        </ul>
      </details>
    </Panel>
  );
}

// ── Unmatched cloud backups ───────────────────────────────────────────────

function UnmatchedPanel() {
  const unmatched = useCloud((s) => s.unmatched);
  const [request, setRequest] = useState<RestoreRequest | null>(null);
  if (unmatched.length === 0) return null;
  return (
    <Panel className="mt-3">
      <PanelHeader icon={Unlink} title="Eşleşmeyen bulut yedekleri" />
      <p className="max-w-[72ch] px-5 pt-1 text-[13px] leading-relaxed text-muted-foreground">
        Drive'da olup bu kütüphanedeki hiçbir oyuna ait olmayan yedekler; genellikle Windows yeniden kurulduktan sonra görülür.
        Bir oyuna geri yüklediğinde yedek klasörü o oyuna bağlanır.
      </p>
      <ul className="px-5 pt-2 pb-3">
        {unmatched.map((u) => (
          <UnmatchedRow key={u.gameId} backup={u} onRestore={setRequest} />
        ))}
      </ul>
      <RestoreDialog request={request} onClose={() => setRequest(null)} />
    </Panel>
  );
}

function UnmatchedRow({ backup, onRestore }: { backup: UnmatchedBackup; onRestore: (r: RestoreRequest) => void }) {
  const games = useLibrary((s) => s.games);
  const [target, setTarget] = useState(backup.suggestedGameId ?? "");
  const targetGame = games.find((g) => g.id === target);
  const selectId = `unmatched-${backup.gameId}`;
  return (
    <li className="flex flex-wrap items-center gap-3 border-b border-hairline py-3 last:border-b-0">
      <div className="min-w-0 flex-1">
        <p className="truncate text-[13px] font-medium text-foreground">{backup.title}</p>
        <p className="mt-0.5 text-[12px] text-muted-foreground">
          <span className="numeric">{backup.snapshotCount}</span> sürüm, en yenisi{" "}
          <span className="numeric">{formatDateTime(backup.latestAt)}</span>,{" "}
          <span className="numeric">{formatBytes(backup.latestSizeBytes)}</span>
        </p>
      </div>
      <label htmlFor={selectId} className="sr-only">
        {backup.title} yedeğini geri yüklenecek oyun
      </label>
      <Select id={selectId} value={target} onChange={(e) => setTarget(e.target.value)} className="w-[220px]">
        <option value="">Oyun seç…</option>
        {games.map((g) => (
          <option key={g.id} value={g.id}>
            {g.title}
          </option>
        ))}
      </Select>
      <Button
        size="sm"
        disabled={!targetGame}
        onClick={() =>
          targetGame &&
          onRestore({
            gameId: targetGame.id,
            title: targetGame.title,
            snapshotId: backup.latestSnapshotId,
            createdAt: backup.latestAt,
            sizeBytes: backup.latestSizeBytes,
            fileCount: null,
            targets: [],
            fromOtherRecord: backup.title,
          })
        }
      >
        <HardDriveDownload />
        Geri yükle
      </Button>
    </li>
  );
}
