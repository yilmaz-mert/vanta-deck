import {
  ArrowLeft,
  Clock,
  CloudUpload,
  FolderOpen,
  HardDrive,
  LoaderCircle,
  Pencil,
  Play,
  Star,
  Trash2,
} from "lucide-react";
import { type CSSProperties, lazy, type ReactNode, Suspense, useState } from "react";
import {
  attempt,
  formatDate,
  mutateGame,
  formatLastPlayed,
  formatPlaytime,
  launchGame,
  useLibrary,
} from "@/app/library";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { GameCover } from "@/components/game/GameCover";
import { PlayingBadge } from "@/components/game/PlayingBadge";
import { SessionClock } from "@/components/game/SessionClock";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { assetUrl, type Game, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

const EditGameDialog = lazy(() => import("./EditGameDialog").then((m) => ({ default: m.EditGameDialog })));

const HEX = /^#[0-9a-f]{6}$/i;

export function GameDetailView({ id }: { id: string }) {
  const game = useLibrary((s) => s.games.find((g) => g.id === id));
  const load = useLibrary((s) => s.load);
  const startedAt = useLibrary((s) => s.running[id]);
  const closeGame = useUiStore((s) => s.closeGame);
  const [editing, setEditing] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState(false);

  if (!game) {
    return load === "loading" ? null : (
      <EmptyState icon={HardDrive} title="Oyun bulunamadı" description="Bu oyun kütüphaneden kaldırılmış olabilir.">
        <Button className="mt-5" onClick={closeGame}>
          <ArrowLeft />
          Kütüphaneye dön
        </Button>
      </EmptyState>
    );
  }

  const accentStyle: CSSProperties & { "--game-accent"?: string } =
    game.accentColor && HEX.test(game.accentColor) ? { "--game-accent": game.accentColor } : {};

  return (
    <div style={accentStyle}>
      <button
        type="button"
        onClick={closeGame}
        className="-ml-2 mb-4 inline-flex h-8 items-center gap-1.5 rounded-lg px-2 text-[13px] text-muted-foreground outline-none hover:bg-elevated hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
      >
        <ArrowLeft className="size-4" aria-hidden />
        Kütüphane
      </button>

      <Hero game={game} />

      <div className="relative -mt-16 flex flex-wrap items-end gap-x-6 gap-y-4 px-6">
        <GameCover
          game={game}
          eager
          className="w-[128px] shrink-0 rounded-[12px] border border-hairline-strong shadow-2xl shadow-black/60"
        />
        <div className="flex min-w-0 flex-1 flex-col gap-4 pb-1">
          <Title game={game} />
          <div className="flex flex-wrap items-center gap-2">
            <PlayControl game={game} startedAt={startedAt} />
            <Button
              onClick={() => void attempt("Klasör açılamadı", () => ipc.library.openFolder(game.id))}
            >
              <FolderOpen />
              Klasörü aç
            </Button>
            <Button onClick={() => setEditing(true)}>
              <Pencil />
              Düzenle
            </Button>
            <FavoriteButton game={game} />
            <Button
              variant="ghost"
              size="icon"
              aria-label="Kütüphaneden kaldır"
              title="Kütüphaneden kaldır"
              onClick={() => setConfirmRemove(true)}
              className="hover:text-destructive"
            >
              <Trash2 />
            </Button>
          </div>
        </div>
      </div>

      <div className="mt-8 grid grid-cols-12 gap-3">
        <Panel className="col-span-12 @3xl:col-span-7">
          <PanelHeader icon={Clock} title="Oynama" />
          <dl className="grid grid-cols-2 gap-x-8 gap-y-5 px-5 pt-3 pb-5">
            <Stat term="Toplam süre" large>
              {formatPlaytime(game.totalPlaytimeSecs) ?? <span className="font-sans text-muted-foreground">Henüz yok</span>}
            </Stat>
            <Stat term="Son oynanma" large>
              {startedAt !== undefined ? (
                <span className="font-sans text-brand-alt">Şu an</span>
              ) : (
                <span className={game.lastPlayedAt === null ? "font-sans text-muted-foreground" : undefined}>
                  {formatLastPlayed(game.lastPlayedAt)}
                </span>
              )}
            </Stat>
            <Stat term="Eklendi">{formatDate(game.addedAt)}</Stat>
            <Stat term="Bu oturum">
              {startedAt !== undefined ? <SessionClock startedAt={startedAt} /> : <span className="text-faint">—</span>}
            </Stat>
          </dl>
        </Panel>

        <CloudSaveSlot />

        <Panel className="col-span-12">
          <PanelHeader icon={HardDrive} title="Kurulum" />
          <dl className="grid gap-4 px-5 pt-3 pb-5 @3xl:grid-cols-2">
            <PathStat term="Başlatma dosyası" value={game.exePath} />
            <PathStat term="Oyun klasörü" value={game.installDir} />
            <PathStat term="Başlatma parametreleri" value={game.launchArgs || "Yok"} muted={!game.launchArgs} />
          </dl>
        </Panel>
      </div>

      <Suspense fallback={null}>{editing ? <EditGameDialog game={game} onClose={() => setEditing(false)} /> : null}</Suspense>
      <RemoveDialog game={game} open={confirmRemove} onOpenChange={setConfirmRemove} />
    </div>
  );
}

function Hero({ game }: { game: Game }) {
  const hero = assetUrl(game.heroPath);
  return (
    <div className="relative h-[260px] overflow-hidden rounded-[18px] border border-hairline bg-surface">
      {hero ? (
        <img src={hero} alt="" width={1920} height={620} decoding="async" draggable={false} className="absolute inset-0 size-full object-cover" />
      ) : (
        <>
          <div
            aria-hidden
            className="absolute inset-0 [background-image:radial-gradient(var(--hairline-strong)_1px,transparent_1px)] [background-size:18px_18px] [mask-image:linear-gradient(to_bottom,black,transparent_85%)]"
          />
          <div aria-hidden className="game-glow absolute inset-0" />
        </>
      )}
      <div aria-hidden className="absolute inset-0 bg-gradient-to-t from-canvas via-canvas/30 to-transparent" />
    </div>
  );
}

function Title({ game }: { game: Game }) {
  const logo = assetUrl(game.logoPath);
  return logo ? (
    <>
      <h1 className="sr-only">{game.title}</h1>
      <img
        src={logo}
        alt=""
        decoding="async"
        draggable={false}
        className="max-h-[84px] max-w-[min(420px,100%)] self-start object-contain object-left drop-shadow-[0_4px_24px_rgb(0_0_0/0.6)]"
      />
    </>
  ) : (
    <h1 className="text-[32px] leading-[1.05] font-semibold tracking-[-0.03em] text-balance text-foreground">{game.title}</h1>
  );
}

function PlayControl({ game, startedAt }: { game: Game; startedAt: number | undefined }) {
  const [starting, setStarting] = useState(false);
  if (startedAt !== undefined) {
    return (
      <PlayingBadge size="lg">
        <span className="numeric text-muted-foreground">
          <SessionClock startedAt={startedAt} />
        </span>
      </PlayingBadge>
    );
  }
  return (
    <Button
      variant="primary"
      className="h-10 px-5"
      disabled={starting}
      onClick={() => {
        setStarting(true);
        void launchGame(game).finally(() => setStarting(false));
      }}
    >
      {starting ? <LoaderCircle className="animate-spin" aria-hidden /> : <Play fill="currentColor" aria-hidden />}
      Oyna
    </Button>
  );
}

function FavoriteButton({ game }: { game: Game }) {
  return (
    <Button
      size="icon"
      aria-pressed={game.isFavorite}
      aria-label={game.isFavorite ? "Favorilerden çıkar" : "Favorilere ekle"}
      title={game.isFavorite ? "Favorilerden çıkar" : "Favorilere ekle"}
      className={cn("size-9", game.isFavorite && "text-brand-alt")}
      onClick={() => void mutateGame("Favori güncellenemedi", () => ipc.library.setFavorite(game.id, !game.isFavorite))}
    >
      <Star fill={game.isFavorite ? "currentColor" : "none"} aria-hidden />
    </Button>
  );
}

/** Step 3 plugs Google Drive save sync in here. */
function CloudSaveSlot() {
  return (
    <Panel className="col-span-12 @3xl:col-span-5">
      <PanelHeader
        icon={CloudUpload}
        title="Cloud Save"
        aside={
          <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
            <StatusDot tone="idle" />
            Henüz bağlanmadı
          </span>
        }
      />
      <div className="flex flex-1 flex-col px-5 pt-2 pb-5">
        <p className="text-[13px] leading-relaxed text-muted-foreground">
          Oyunu kapattığında kayıt dosyaların sıkıştırılıp Google Drive'a yedeklenecek; son beş sürüm saklanacak.
        </p>
        <div className="mt-auto flex items-center gap-3 pt-4">
          <Button size="sm" disabled>
            <CloudUpload />
            Kayıt klasörünü bağla
          </Button>
          <span className="text-[12px] text-faint">Adım 3'te etkinleşir</span>
        </div>
      </div>
    </Panel>
  );
}

function Stat({ term, large = false, children }: { term: string; large?: boolean; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className={cn("numeric mt-1 truncate text-foreground", large ? "text-[22px] tracking-[-0.02em]" : "text-[13px]")}>
        {children}
      </dd>
    </div>
  );
}

function PathStat({ term, value, muted = false }: { term: string; value: string; muted?: boolean }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd
        className={cn("numeric mt-1 truncate text-[12px] select-text", muted ? "text-muted-foreground" : "text-foreground")}
        title={value}
      >
        {value}
      </dd>
    </div>
  );
}

function RemoveDialog({ game, open, onOpenChange }: { game: Game; open: boolean; onOpenChange: (open: boolean) => void }) {
  const [removing, setRemoving] = useState(false);
  const remove = async () => {
    setRemoving(true);
    const done = await attempt("Oyun kaldırılamadı", () => ipc.library.remove(game.id));
    setRemoving(false);
    if (done === null) return;
    onOpenChange(false);
    useUiStore.getState().closeGame();
    notify({ tone: "success", title: `${game.title} kütüphaneden kaldırıldı` });
  };

  return (
    <Dialog open={open} onOpenChange={(next) => !removing && onOpenChange(next)}>
      <DialogContent
        size="sm"
        title={`${game.title} kaldırılsın mı?`}
        description="Yalnızca Vanta Deck kaydı, oynama geçmişi ve önbellekteki kapak görselleri silinir. Oyun dosyalarına dokunulmaz."
      >
        <DialogBody className="pb-1">
          <p className="numeric truncate rounded-lg border border-hairline bg-canvas px-3 py-2 text-[12px] text-muted-foreground" title={game.installDir}>
            {game.installDir}
          </p>
        </DialogBody>
        <DialogFooter className="justify-end">
          <Button onClick={() => onOpenChange(false)} disabled={removing}>
            Vazgeç
          </Button>
          <Button
            className="border-destructive/40 text-destructive hover:border-destructive/60"
            disabled={removing}
            onClick={() => void remove()}
          >
            {removing ? <LoaderCircle className="animate-spin" aria-hidden /> : <Trash2 />}
            Kütüphaneden kaldır
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
