import { FileSearch, ImageUp, Sparkles, X } from "lucide-react";
import { type FormEvent, lazy, type ReactNode, Suspense, useState } from "react";
import { mutateGame, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { GameCover } from "@/components/game/GameCover";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Field, Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { type ArtworkKind, assetUrl, dialogs, type Game, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

const ArtworkPicker = lazy(() => import("./ArtworkPicker").then((m) => ({ default: m.ArtworkPicker })));

export const KIND_LABEL: Record<ArtworkKind, string> = { cover: "Kapak", hero: "Hero görseli", logo: "Logo" };

type Tab = "details" | "artwork";

export function EditGameDialog({ game, onClose }: { game: Game; onClose: () => void }) {
  const [tab, setTab] = useState<Tab>("details");
  const [picker, setPicker] = useState<ArtworkKind | null>(null);
  const [busy, setBusy] = useState(false);

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent
        size="lg"
        title={picker ? `${KIND_LABEL[picker]} seç` : "Oyunu düzenle"}
        description={picker ? "SteamGridDB'den bir görsel seç; bilgisayarına indirilip yerel olarak saklanır." : game.title}
      >
        {picker ? (
          <Suspense fallback={null}>
            <ArtworkPicker game={game} kind={picker} onDone={() => setPicker(null)} />
          </Suspense>
        ) : (
          <>
            <div role="tablist" aria-label="Düzenleme bölümleri" className="flex gap-1 border-b border-hairline px-6">
              {(["details", "artwork"] as const).map((t) => (
                <button
                  key={t}
                  id={`edit-tab-${t}`}
                  type="button"
                  role="tab"
                  aria-selected={tab === t}
                  aria-controls={`edit-panel-${t}`}
                  onClick={() => setTab(t)}
                  className={cn(
                    "-mb-px h-9 border-b-2 px-2 text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring",
                    tab === t ? "border-brand text-foreground" : "border-transparent text-muted-foreground hover:text-foreground",
                  )}
                >
                  {t === "details" ? "Bilgiler" : "Görseller"}
                </button>
              ))}
            </div>
            {tab === "details" ? (
              <DetailsForm game={game} busy={busy} setBusy={setBusy} onClose={onClose} />
            ) : (
              <ArtworkSlots game={game} busy={busy} setBusy={setBusy} onPick={setPicker} />
            )}
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}

interface PanelProps {
  game: Game;
  busy: boolean;
  setBusy: (busy: boolean) => void;
}

function DetailsForm({ game, busy, setBusy, onClose }: PanelProps & { onClose: () => void }) {
  const [title, setTitle] = useState(game.title);
  const [exePath, setExePath] = useState(game.exePath);
  const [launchArgs, setLaunchArgs] = useState(game.launchArgs);
  const [launchViaSteam, setLaunchViaSteam] = useState(game.launchViaSteam);

  const pickExe = async () => {
    const picked = await dialogs.pickExe("Başlatma dosyasını seç");
    if (picked) setExePath(picked);
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    const updated = await mutateGame("Değişiklikler kaydedilemedi", () =>
      ipc.library.update(game.id, { title, exePath, launchArgs, launchViaSteam }),
    );
    setBusy(false);
    if (!updated) return;
    notify({ tone: "success", title: "Değişiklikler kaydedildi" });
    onClose();
  };

  return (
    <form id="edit-panel-details" role="tabpanel" aria-labelledby="edit-tab-details" onSubmit={(e) => void submit(e)} className="contents">
      <DialogBody className="flex flex-col gap-4 pt-5">
        <Field id="edit-title" label="Oyun adı">
          <Input id="edit-title" value={title} onChange={(e) => setTitle(e.target.value)} maxLength={200} required />
        </Field>
        <Field id="edit-exe" label="Başlatma dosyası (.exe)" hint="Oyun bu klasörde çalışma dizini olarak başlatılır.">
          <div className="flex gap-2">
            <Input id="edit-exe" readOnly value={exePath} className="numeric text-[12px]" onClick={() => void pickExe()} />
            <Button onClick={() => void pickExe()}>
              <FileSearch />
              Değiştir
            </Button>
          </div>
        </Field>
        <Field
          id="edit-args"
          label="Başlatma parametreleri"
          hint={
            <>
              Boşlukla ayır; boşluk içeren değeri tırnakla: <span className="numeric">-windowed "-config=C:\My Games\a.ini"</span>
            </>
          }
        >
          <Input
            id="edit-args"
            value={launchArgs}
            onChange={(e) => setLaunchArgs(e.target.value)}
            placeholder="Yok"
            className="numeric text-[12px]"
            maxLength={2000}
            spellCheck={false}
          />
        </Field>
        {game.steamAppId !== null ? (
          <div className="flex items-start gap-4">
            <div className="min-w-0 flex-1">
              <p id="edit-steam-title" className="text-[13px] font-medium text-foreground">
                Steam üzerinden başlat
              </p>
              <p id="edit-steam-desc" className="mt-0.5 text-[12px] leading-relaxed text-faint">
                Steam korumalı oyunlar böyle açılır (uygulama no <span className="numeric">{game.steamAppId}</span>). Açıkken
                yukarıdaki parametreler uygulanmaz; Steam'deki başlatma seçeneklerini kullan.
              </p>
            </div>
            <Switch
              checked={launchViaSteam}
              onCheckedChange={setLaunchViaSteam}
              aria-labelledby="edit-steam-title"
              aria-describedby="edit-steam-desc"
            />
          </div>
        ) : null}
      </DialogBody>
      <DialogFooter className="justify-end">
        <Button onClick={onClose} disabled={busy}>
          Vazgeç
        </Button>
        <Button type="submit" variant="primary" disabled={busy || title.trim() === ""}>
          {busy ? <VantaLoader tone="mono" /> : null}
          Kaydet
        </Button>
      </DialogFooter>
    </form>
  );
}

function ArtworkSlots({ game, busy, setBusy, onPick }: PanelProps & { onPick: (kind: ArtworkKind) => void }) {
  const sgdbConfigured = useLibrary((s) => s.sgdbConfigured);
  const openSettings = useUiStore((s) => s.openSettings);

  const run = async (title: string, action: () => Promise<Game>) => {
    setBusy(true);
    await mutateGame(title, action);
    setBusy(false);
  };

  const pickLocal = async (kind: ArtworkKind) => {
    const path = await dialogs.pickImage(`${KIND_LABEL[kind]} için görsel seç`);
    if (path) await run("Görsel eklenemedi", () => ipc.artwork.setLocal(game.id, kind, path));
  };

  return (
    <div id="edit-panel-artwork" role="tabpanel" aria-labelledby="edit-tab-artwork" className="contents">
      <DialogBody className="pt-5">
        {sgdbConfigured === false ? (
          <p className="mb-4 rounded-lg border border-hairline bg-canvas px-3.5 py-2.5 text-[12px] leading-relaxed text-muted-foreground">
            SteamGridDB'den seçmek için{" "}
            <button type="button" className="text-foreground underline underline-offset-2 hover:text-brand" onClick={() => openSettings("library")}>
              Ayarlar
            </button>
            'dan API anahtarı ekle. Yerel görseller anahtarsız da kullanılabilir.
          </p>
        ) : null}
        <div className="flex flex-col gap-6">
          <Slot
            kind="cover"
            preview={<GameCover game={game} className="w-[132px] rounded-[10px] border border-hairline" />}
            game={game}
            busy={busy}
            canSearch={sgdbConfigured === true}
            onPick={onPick}
            onLocal={pickLocal}
            onClear={(kind) => run("Görsel kaldırılamadı", () => ipc.artwork.clear(game.id, kind))}
          />
          <Slot
            kind="hero"
            preview={<WidePreview path={game.heroPath} />}
            game={game}
            busy={busy}
            canSearch={sgdbConfigured === true}
            onPick={onPick}
            onLocal={pickLocal}
            onClear={(kind) => run("Görsel kaldırılamadı", () => ipc.artwork.clear(game.id, kind))}
          />
          <Slot
            kind="logo"
            preview={<WidePreview path={game.logoPath} contain />}
            game={game}
            busy={busy}
            canSearch={sgdbConfigured === true}
            onPick={onPick}
            onLocal={pickLocal}
            onClear={(kind) => run("Görsel kaldırılamadı", () => ipc.artwork.clear(game.id, kind))}
          />
        </div>
      </DialogBody>
    </div>
  );
}

const SLOT_HINT: Record<ArtworkKind, string> = {
  cover: "Kütüphane kartında görünür. 600×900 (2:3) önerilir.",
  hero: "Oyun sayfasının üst şeridi. Geniş, 1920×620 civarı.",
  logo: "Hero üzerinde başlığın yerine geçer. Saydam PNG önerilir.",
};

function Slot({
  kind,
  preview,
  game,
  busy,
  canSearch,
  onPick,
  onLocal,
  onClear,
}: {
  kind: ArtworkKind;
  preview: ReactNode;
  game: Game;
  busy: boolean;
  canSearch: boolean;
  onPick: (kind: ArtworkKind) => void;
  onLocal: (kind: ArtworkKind) => Promise<void>;
  onClear: (kind: ArtworkKind) => Promise<void>;
}) {
  const path = kind === "cover" ? game.coverPath : kind === "hero" ? game.heroPath : game.logoPath;
  return (
    <section className="flex items-start gap-5">
      <div className="w-[240px] shrink-0">{preview}</div>
      <div className="min-w-0 flex-1 pt-1">
        <h3 className="text-[13px] font-medium text-foreground">{KIND_LABEL[kind]}</h3>
        <p className="mt-0.5 text-[12px] leading-relaxed text-faint">{SLOT_HINT[kind]}</p>
        <div className="mt-3 flex flex-wrap gap-2">
          <Button size="sm" disabled={busy || !canSearch} onClick={() => onPick(kind)}>
            <Sparkles />
            SteamGridDB'den seç
          </Button>
          <Button size="sm" disabled={busy} onClick={() => void onLocal(kind)}>
            <ImageUp />
            Yerel dosya
          </Button>
          {path ? (
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => void onClear(kind)}>
              <X />
              Kaldır
            </Button>
          ) : null}
        </div>
      </div>
    </section>
  );
}

function WidePreview({ path, contain = false }: { path: string | null; contain?: boolean }) {
  const src = assetUrl(path);
  return (
    <div className="relative grid h-[96px] place-items-center overflow-hidden rounded-[10px] border border-hairline bg-canvas">
      {src ? (
        <img
          src={src}
          alt=""
          loading="lazy"
          decoding="async"
          className={cn("absolute inset-0 size-full", contain ? "object-contain p-3" : "object-cover")}
        />
      ) : (
        <span className="text-[12px] text-faint">Görsel yok</span>
      )}
    </div>
  );
}
