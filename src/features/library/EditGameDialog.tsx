import { Ban, FileSearch, FolderOpen, ImageUp, ListX, RotateCcw, ScanSearch, TimerOff, X } from "lucide-react";
import { type FormEvent, lazy, type ReactNode, Suspense, useState } from "react";
import { mutateGame, useLibrary } from "@/app/library";
import { notify } from "@/app/notices";
import { useUiStore } from "@/app/ui-store";
import { ignoreGame } from "@/app/uninstall";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { GameCover } from "@/components/game/GameCover";
import { Button } from "@/components/ui/button";
import { DeleteList, DeleteRow } from "@/components/ui/delete-parts";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Field, Input } from "@/components/ui/input";
import { getT, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { isPackaged, startsThroughStore, STORE_NAME } from "@/lib/stores";
import { type ArtworkKind, assetUrl, dialogs, type Game, ipc } from "@/lib/tauri";
import { cn } from "@/lib/utils";

const ArtworkPicker = lazy(() => import("./ArtworkPicker").then((m) => ({ default: m.ArtworkPicker })));

type Tab = "details" | "artwork";
type Details = Pick<Game, "title" | "exePath" | "launchArgs">;

export function EditGameDialog({ game, onClose }: { game: Game; onClose: () => void }) {
  const e = useT().library.edit;
  const [tab, setTab] = useState<Tab>("details");
  const [picker, setPicker] = useState<ArtworkKind | null>(null);
  const [busy, setBusy] = useState(false);
  const [notGame, setNotGame] = useState(false);
  // Held here: the form goes away with its tab and behind the picture picker.
  const [details, setDetails] = useState<Details>({ title: game.title, exePath: game.exePath, launchArgs: game.launchArgs });

  if (notGame) return <NotGame game={game} onBack={() => setNotGame(false)} onClose={onClose} />;
  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent
        size="lg"
        title={picker ? e.pickKind(e.kinds[picker]) : e.title}
        description={picker ? e.pickerHint : game.title}
      >
        {picker ? (
          <Suspense fallback={null}>
            <ArtworkPicker game={game} kind={picker} onDone={() => setPicker(null)} />
          </Suspense>
        ) : (
          <>
            <div role="tablist" aria-label={e.sections} className="flex gap-1 border-b border-hairline px-6">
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
                  {e.tabs[t]}
                </button>
              ))}
            </div>
            {tab === "details" ? (
              <DetailsForm
                game={game}
                busy={busy}
                setBusy={setBusy}
                details={details}
                onEdit={(change) => setDetails((d) => ({ ...d, ...change }))}
                onClose={onClose}
                onNotGame={() => setNotGame(true)}
              />
            ) : (
              <ArtworkSlots game={game} busy={busy} setBusy={setBusy} onPick={setPicker} />
            )}
          </>
        )}
      </DialogContent>
    </Dialog>
  );
}

/**
 * "Bu bir oyun değil": the only way out of the library that forgets the hours
 * and the notes too, so it is asked. "Vazgeç" covers the place of the first click.
 */
function NotGame({ game, onBack, onClose }: { game: Game; onBack: () => void; onClose: () => void }) {
  const t = useT();
  const n = t.remove.notGame;
  const [busy, setBusy] = useState(false);
  const leave = async () => {
    setBusy(true);
    const left = await ignoreGame(game);
    setBusy(false);
    if (left) onClose();
  };
  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent art={<GameCover game={game} eager className="w-14 shrink-0 rounded-lg border border-card-border" />} title={n.title} description={n.text(game.title)}>
        <DialogBody>
          <DeleteList label={n.title}>
            <DeleteRow icon={FolderOpen} title={n.files} path={game.installDir} />
            <DeleteRow icon={TimerOff} title={n.hours} />
            <DeleteRow icon={RotateCcw} title={n.undo} />
          </DeleteList>
        </DialogBody>
        <DialogFooter>
          <Button className="flex-1" autoFocus disabled={busy} onClick={onBack}>
            {t.common.cancel}
          </Button>
          <Button variant="danger" disabled={busy} onClick={() => void leave()}>
            {busy ? <VantaLoader size={16} tone="mono" /> : <ListX />}
            {n.yes}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

interface PanelProps {
  game: Game;
  busy: boolean;
  setBusy: (busy: boolean) => void;
}

interface DetailsProps extends PanelProps {
  details: Details;
  onEdit: (change: Partial<Details>) => void;
  onClose: () => void;
  onNotGame: () => void;
}

function DetailsForm({ game, busy, setBusy, details, onEdit, onClose, onNotGame }: DetailsProps) {
  const t = useT();
  const e = t.library.edit;
  const { title, exePath, launchArgs } = details;

  const pickExe = async () => {
    const picked = await dialogs.pickExe(e.pickExe);
    if (picked) onEdit({ exePath: picked });
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    const updated = await mutateGame(getT().library.edit.saveFailed, () =>
      ipc.library.update(game.id, { title, exePath, launchArgs, launchViaSteam: game.launchViaSteam }),
    );
    setBusy(false);
    if (!updated) return;
    notify({ tone: "success", title: getT().library.edit.saved });
    onClose();
  };

  return (
    <form id="edit-panel-details" role="tabpanel" aria-labelledby="edit-tab-details" onSubmit={(event) => void submit(event)} className="contents">
      <DialogBody className="flex flex-col gap-4 pt-5">
        <Field id="edit-title" label={e.name}>
          <Input id="edit-title" value={title} onChange={(event) => onEdit({ title: event.target.value })} maxLength={200} required />
        </Field>
        <Field id="edit-exe" label={e.exe} hint={e.exeHint}>
          <div className="flex gap-2">
            <Input id="edit-exe" readOnly value={exePath} className="numeric text-[12px]" onClick={() => void pickExe()} />
            <Button onClick={() => void pickExe()}>
              <FileSearch />
              {t.common.change}
            </Button>
          </div>
        </Field>
        {/* An Xbox game starts only through Windows and takes no arguments; a store switch lives on the game page. */}
        {isPackaged(game) ? null : (
          <Field
            id="edit-args"
            label={e.args}
            hint={
              game.store && startsThroughStore(game) ? (
                t.library.launch.argsStore(STORE_NAME[game.store])
              ) : (
                <Rich text={e.argsHint} values={{ example: <span className="numeric">-windowed "-config=C:\My Games\a.ini"</span> }} />
              )
            }
          >
            <Input
              id="edit-args"
              value={launchArgs}
              onChange={(event) => onEdit({ launchArgs: event.target.value })}
              placeholder={e.none}
              className="numeric text-[12px]"
              maxLength={2000}
              spellCheck={false}
            />
          </Field>
        )}
      </DialogBody>
      <DialogFooter className="justify-end">
        <Button variant="ghost" className="mr-auto" onClick={onNotGame} disabled={busy}>
          <Ban />
          {t.remove.notGame.open}
        </Button>
        <Button variant="ghost" onClick={onClose} disabled={busy}>
          {t.common.cancel}
        </Button>
        <Button type="submit" variant="primary" disabled={busy || title.trim() === ""}>
          {busy ? <VantaLoader tone="mono" /> : null}
          {t.common.save}
        </Button>
      </DialogFooter>
    </form>
  );
}

function ArtworkSlots({ game, busy, setBusy, onPick }: PanelProps & { onPick: (kind: ArtworkKind) => void }) {
  const t = useT();
  const e = t.library.edit;
  const sgdbConfigured = useLibrary((s) => s.sgdbConfigured);
  const openSettings = useUiStore((s) => s.openSettings);

  const run = async (title: string, action: () => Promise<Game>) => {
    setBusy(true);
    await mutateGame(title, action);
    setBusy(false);
  };

  const pickLocal = async (kind: ArtworkKind) => {
    const path = await dialogs.pickImage(e.pickImage(e.kinds[kind]), t.common.image);
    if (path) await run(e.imageAddFailed, () => ipc.artwork.setLocal(game.id, kind, path));
  };

  return (
    <div id="edit-panel-artwork" role="tabpanel" aria-labelledby="edit-tab-artwork" className="contents">
      <DialogBody className="pt-5">
        {sgdbConfigured === false ? (
          <p className="mb-4 rounded-lg border border-hairline bg-canvas px-3.5 py-2.5 text-[12px] leading-relaxed text-muted-foreground">
            <Rich
              text={e.needKey}
              values={{
                settings: (
                  <button type="button" className="text-brand underline-offset-2 hover:underline focus-visible:underline" onClick={() => openSettings("library")}>
                    {e.settings}
                  </button>
                ),
              }}
            />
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
            onClear={(kind) => run(e.imageRemoveFailed, () => ipc.artwork.clear(game.id, kind))}
          />
          <Slot
            kind="hero"
            preview={<WidePreview path={game.heroPath} />}
            game={game}
            busy={busy}
            canSearch={sgdbConfigured === true}
            onPick={onPick}
            onLocal={pickLocal}
            onClear={(kind) => run(e.imageRemoveFailed, () => ipc.artwork.clear(game.id, kind))}
          />
          <Slot
            kind="logo"
            preview={<WidePreview path={game.logoPath} contain />}
            game={game}
            busy={busy}
            canSearch={sgdbConfigured === true}
            onPick={onPick}
            onLocal={pickLocal}
            onClear={(kind) => run(e.imageRemoveFailed, () => ipc.artwork.clear(game.id, kind))}
          />
        </div>
      </DialogBody>
    </div>
  );
}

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
  const e = useT().library.edit;
  const path = kind === "cover" ? game.coverPath : kind === "hero" ? game.heroPath : game.logoPath;
  return (
    <section className="flex items-start gap-5">
      <div className="w-[240px] shrink-0">{preview}</div>
      <div className="min-w-0 flex-1 pt-1">
        <h3 className="text-[13px] font-medium text-foreground">{e.kinds[kind]}</h3>
        <p className="mt-0.5 text-[12px] leading-relaxed text-faint">{e.slotHints[kind]}</p>
        <div className="mt-3 flex flex-wrap gap-2">
          <Button size="sm" disabled={busy || !canSearch} onClick={() => onPick(kind)}>
            <ScanSearch />
            {e.fromSgdb}
          </Button>
          <Button size="sm" disabled={busy} onClick={() => void onLocal(kind)}>
            <ImageUp />
            {e.localFile}
          </Button>
          {path ? (
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => void onClear(kind)}>
              <X />
              {e.remove}
            </Button>
          ) : null}
        </div>
      </div>
    </section>
  );
}

function WidePreview({ path, contain = false }: { path: string | null; contain?: boolean }) {
  const e = useT().library.edit;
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
        <span className="text-[12px] text-faint">{e.noImage}</span>
      )}
    </div>
  );
}
