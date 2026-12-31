import { ChevronDown, CircleAlert, Download, File, FolderDown, FolderInput, HardDrive, ListChecks, ListX, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { closeConfirm, confirmDownload, formatSize, loadTorrentSettings, useTorrents } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { intlTag, useT } from "@/i18n";
import { Dot } from "@/i18n/rich";
import { plainSize } from "@/lib/format";
import { bringIntoView } from "@/lib/reveal";
import {
  type DestinationSpace,
  dialogs,
  type Drive,
  errorMessage,
  failureText,
  type FilmContent,
  IpcCallError,
  ipc,
  type TorrentInspectUpdate,
  type TorrentPreview,
  type TorrentPreviewFile,
} from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { AutoInstallSection, useAutoInstallChoice } from "./AutoInstallParts";
import { discUnits, type FileRole, fileRole, installerOf, languageOf, type LeftOut, leftOut, mediaGroups, subtitleLanguage, videosAre } from "./file-roles";
import { driveOf, mayNotInstall, missingBytes } from "./space-check";
import { useFolderAnswer } from "./use-folder-answer";

/**
 * The one place a download can start: how much comes and whether it fits, then
 * "Bitince kur", then (closed) which files and where to. Nothing is added until
 * the user presses İndir. The window is the same from the moment the file list
 * is asked for: the list fills in, nothing moves. Mounted once by the shell.
 */
export function ConfirmDialog() {
  const confirm = useTorrents((s) => s.confirm);
  return (
    <Dialog open={confirm !== null} onOpenChange={(open) => (open ? undefined : closeConfirm())}>
      {confirm === null ? null : confirm.state === "failed" ? (
        <FailedContent key={confirm.id} update={confirm} />
      ) : (
        <Question key={confirm.id} title={confirm.title} preview={confirm.state === "ready" ? confirm.preview : null} />
      )}
    </Dialog>
  );
}

function FailedContent({ update }: { update: TorrentInspectUpdate & { state: "failed" } }) {
  const t = useT();
  return (
    <DialogContent title={t.torrent.confirm.failed} description={update.title} size="sm">
      <DialogBody>
        <p className="flex items-start gap-3 text-[13px] leading-relaxed text-foreground" role="alert">
          <TriangleAlert className="mt-0.5 size-4 shrink-0 text-destructive" aria-hidden />
          {failureText(update)}
        </p>
      </DialogBody>
      <DialogFooter className="justify-end">
        <Button onClick={closeConfirm}>{t.common.close}</Button>
      </DialogFooter>
    </DialogContent>
  );
}

const askRoom = (folder: string | null) => ipc.torrents.destinationSpace(folder, false);
const askFilmRoom = (folder: string | null) => ipc.torrents.destinationSpace(folder, true);

type Room = { space: DestinationSpace | null; refused: string | null; reading: boolean };

/** The room where the download would go (`null` = the settings' folder, with `film` the one for films). */
function useRoom(folder: string | null, film: boolean): Room & { folder: string | null } {
  const answer = useFolderAnswer(folder, film ? askFilmRoom : askRoom);
  const reading = answer === null || answer.folder !== folder;
  if (answer === null) return { folder, space: null, refused: null, reading };
  if (answer.value !== null) return { folder: answer.folder, space: answer.value, refused: null, reading };
  // A folder downloads may not go to; any other failure only leaves the figure out.
  const refused = answer.error instanceof IpcCallError && answer.error.kind === "invalidInput";
  return { folder: answer.folder, space: refused ? null : { freeBytes: null, pendingBytes: 0 }, refused: refused ? errorMessage(answer.error) : null, reading };
}

/** The drive with the most room, if it could take `needed` and the game too; asked only when the chosen one cannot. */
function useRoomyDrive(needed: number | null, not: string | null): Drive | null {
  const [drives, setDrives] = useState<Drive[]>([]);
  const ask = needed !== null;
  useEffect(() => {
    if (!ask) return;
    let gone = false;
    ipc.storage
      .drives(false)
      .then((d) => !gone && setDrives(d))
      .catch(() => {});
    return () => {
      gone = true;
    };
  }, [ask]);
  if (needed === null) return null;
  return drives.filter((d) => driveOf(d.mount) !== not && d.freeBytes > needed * 3).sort((a, b) => b.freeBytes - a.freeBytes)[0] ?? null;
}

function Question({ title, preview }: { title: string; preview: TorrentPreview | null }) {
  const t = useT();
  const c = t.torrent.confirm;
  const adding = useTorrents((s) => s.adding);
  const settingsDir = useTorrents((s) => s.settings?.downloadDir ?? "");
  useEffect(loadTorrentSettings, []);
  const [picked, setPicked] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  // What was left out: empty until the user leaves something out, also before the list is there.
  const [left, setLeft] = useState<ReadonlySet<number>>(new Set());

  const files = preview?.files ?? [];
  const content = preview?.content ?? null;
  // Only a fully listed torrent can be picked from; a longer one downloads whole, and so does a single disc: it plays only complete.
  const selectable = preview === null || (files.length >= preview.fileCount && (content !== "disc" || discUnits(files).length > 1));
  const needed = selectable ? files.reduce((sum, f, i) => (left.has(i) ? sum : sum + f.bytes), 0) : preview.totalBytes;
  // A film first, whatever program lies beside it. Until the whole list is known, the likely answer.
  const installer = content !== null ? null : (preview !== null && installerOf(files)) || (preview === null || !selectable ? "repack" : null);
  const lack = leftOut(files, left);
  const missed = lack?.kind !== "everything" && installer === null ? null : lack;

  const own = preview?.destination ?? settingsDir;
  const destination = picked ?? own;
  // Asked again only when films really go somewhere else.
  const room = useRoom(picked, content !== null && own !== settingsDir);
  const drive = driveOf(room.folder ?? own);
  const missing = room.space ? missingBytes(room.space, needed) : 0;
  const roomy = useRoomyDrive(missing > 0 ? needed : null, drive);
  const auto = useAutoInstallChoice(destination);
  const plan = installer === "repack" ? auto.plan : null;
  const gameRoom = auto.check?.value?.freeBytes ?? null;
  const beside = auto.root !== null && driveOf(auto.root) === driveOf(destination) ? room.space : null;

  const pick = async () => {
    const folder = await dialogs.pickFolder(t.torrent.disk.pickFolder);
    if (folder) setPicked(folder);
  };
  const start = () => void confirmDownload(picked, preview && selectable ? [...files.keys()].filter((i) => !left.has(i)) : null, plan);
  const cannot = adding || preview === null || lack?.kind === "everything" || room.reading || (installer === "repack" && auto.blocked);
  const elsewhere = missing > 0 || room.refused !== null;

  return (
    <DialogContent title={preview?.name ?? title} size="md" resizes>
      {/* The scrollbar keeps its room: opening the list pushes nothing aside. */}
      <DialogBody className="flex flex-col pr-[14px] [scrollbar-gutter:stable]">
        {room.refused !== null ? (
          <Trouble tone="error" title={c.refused}>
            {room.refused}
          </Trouble>
        ) : missing > 0 && room.space ? (
          <Trouble tone="warning" title={c.noRoom(drive)}>
            {room.space.pendingBytes > 0
              ? c.noRoomPromised(plainSize(needed), plainSize(room.space.freeBytes ?? 0), plainSize(room.space.pendingBytes), plainSize(missing))
              : c.noRoomBody(plainSize(needed), plainSize(room.space.freeBytes ?? 0), plainSize(missing))}{" "}
            {roomy ? c.roomElsewhere(driveOf(roomy.mount) ?? roomy.mount, plainSize(roomy.freeBytes)) : c.makeRoom}
          </Trouble>
        ) : (
          <p className="flex min-h-6 items-center gap-3 text-[13px] text-foreground" role="status">
            {preview === null ? (
              <>
                <VantaLoader size={16} className="shrink-0" />
                <span className="min-w-0">
                  {c.listing} <span className="text-muted-foreground">{c.listingHint}</span>
                </span>
              </>
            ) : (
              <>
                <HardDrive className="size-4 shrink-0 text-muted-foreground" aria-hidden />
                <span className="min-w-0">
                  <span className="font-medium">{c.comes(plainSize(needed))}</span>
                  {room.space ? (
                    <span className="text-muted-foreground" title={room.space.pendingBytes > 0 ? c.promisedHint : undefined}>
                      <Dot />
                      {room.space.freeBytes === null ? c.freeUnknown : c.freeOn(drive, plainSize(room.space.freeBytes))}
                      {room.space.pendingBytes > 0 ? ` (${c.promised(plainSize(room.space.pendingBytes))})` : null}
                    </span>
                  ) : null}
                </span>
              </>
            )}
          </p>
        )}

        <AutoInstallSection
          choice={auto}
          content={content}
          installer={installer}
          setupBytes={preview ? needed : null}
          tight={missing === 0 && mayNotInstall(gameRoom, needed, beside)}
          disabled={adding}
        />

        <FilesAndFolder
          open={open}
          onOpen={setOpen}
          preview={preview}
          selectable={selectable}
          left={left}
          onLeft={setLeft}
          bytes={needed}
          missed={missed}
          automatic={plan !== null}
          destination={destination}
          disabled={adding}
          onPick={() => void pick()}
        />
      </DialogBody>
      <DialogFooter className="justify-end">
        {elsewhere ? null : <p className="mr-auto min-w-0 text-[12px] text-faint">{c.untilConfirmed}</p>}
        <Button variant="ghost" onClick={closeConfirm} disabled={adding}>
          {t.common.cancel}
        </Button>
        {room.refused !== null ? null : (
          <Button variant={elsewhere ? "secondary" : "primary"} onClick={start} disabled={cannot}>
            {adding ? <VantaLoader tone="mono" /> : <Download />}
            {elsewhere ? c.downloadAnyway : c.download}
          </Button>
        )}
        {elsewhere ? (
          <Button variant="primary" onClick={() => void pick()} disabled={adding}>
            <FolderInput />
            {c.otherFolder}
          </Button>
        ) : null}
      </DialogFooter>
    </DialogContent>
  );
}

/** Takes the place of the line that says how much comes: it cannot go there. */
function Trouble({ tone, title, children }: { tone: "warning" | "error"; title: string; children: ReactNode }) {
  const warning = tone === "warning";
  const Icon = warning ? TriangleAlert : CircleAlert;
  return (
    <div
      role={warning ? "status" : "alert"}
      className={cn(
        "flex items-start gap-3 rounded-xl border px-4 py-3 text-[13px] leading-relaxed text-foreground",
        warning ? "border-warning/40 bg-warning/10" : "border-destructive/40 bg-destructive/10",
      )}
    >
      <Icon className={cn("mt-[3px] size-4 shrink-0", warning ? "text-warning" : "text-destructive")} aria-hidden />
      <div className="min-w-0">
        <p className="font-medium">{title}</p>
        <p className="mt-0.5 text-muted-foreground">{children}</p>
      </div>
    </div>
  );
}

interface ListProps {
  selectable: boolean;
  left: ReadonlySet<number>;
  onLeft: (left: ReadonlySet<number>) => void;
  /** What the game would miss. */
  missed: LeftOut | null;
  /** Vanta is to install it by itself. */
  automatic: boolean;
  disabled: boolean;
}

/** A closed row: which files come and where to. Most people never need to open it. */
function FilesAndFolder({
  open,
  onOpen,
  preview,
  bytes,
  destination,
  onPick,
  ...list
}: ListProps & {
  open: boolean;
  onOpen: (open: boolean) => void;
  /** `null` while the list is being fetched. */
  preview: TorrentPreview | null;
  bytes: number;
  destination: string;
  onPick: () => void;
}) {
  const t = useT();
  const c = t.torrent.confirm;
  const part = useRef<HTMLDivElement>(null);
  const shown = open && preview !== null;
  // Opened, the window has grown to its limit: this part moves to the top, one scroll shows the rest.
  useEffect(() => {
    if (!shown) return;
    const timer = window.setTimeout(() => bringIntoView(part.current, 0), 40);
    return () => window.clearTimeout(timer);
  }, [shown]);
  const total = preview?.fileCount ?? 0;
  const [before, after] = c.into;
  const flaw = list.missed === null ? null : list.missed.kind === "everything" ? c.nothing : list.missed.kind === "languages" ? c.noLanguage : c.lacksShort;
  const head = (
    <>
      <ListChecks className={cn("mt-px size-4 shrink-0", preview === null ? "text-faint" : "text-muted-foreground")} aria-hidden />
      <span className="min-w-0 flex-1">
        <span className={cn("block text-[13px] font-medium", preview === null ? "text-muted-foreground" : "text-foreground")}>{c.filesAndFolder}</span>
        <span className="mt-0.5 flex min-w-0 items-baseline text-[12px] leading-relaxed whitespace-pre text-muted-foreground">
          <span className="shrink-0">
            {preview === null ? c.filesSoon : list.left.size === 0 ? c.everyFile(total) : c.someFiles(total - list.left.size, total)}
            <Dot />
          </span>
          {/* Open, the folder stands right below; the size follows every tick. */}
          {shown ? (
            <span className="numeric shrink-0">{plainSize(bytes)}</span>
          ) : (
            <>
              <span className="shrink-0">{before}</span>
              <span className="numeric min-w-0 truncate" title={destination}>
                {destination}
              </span>
              <span className="shrink-0">{after}</span>
            </>
          )}
        </span>
      </span>
    </>
  );
  return (
    <div ref={part} className={cn("mt-4 border-t border-hairline pt-2", shown && "pb-2")}>
      {preview === null ? (
        <div className="-mx-2.5 flex items-start gap-3 px-2.5 py-2">{head}</div>
      ) : (
        // Stays on top while a long list scrolls under it: the count and the size are always in sight.
        <div className={cn("-mx-2.5 bg-popover", shown && "sticky top-0 z-[1]")}>
          <button
            type="button"
            aria-expanded={open}
            onClick={() => onOpen(!open)}
            className="flex w-full items-start gap-3 rounded-lg px-2.5 py-2 text-left outline-none transition-colors duration-150 hover:bg-highlight focus-visible:ring-2 focus-visible:ring-ring"
          >
            {head}
            {flaw !== null ? (
              <span className="mt-px shrink-0 text-warning" title={flaw}>
                <TriangleAlert className="size-4" aria-label={flaw} />
              </span>
            ) : null}
            <ChevronDown className={cn("mt-px size-4 shrink-0 text-muted-foreground transition-transform duration-150 ease-out", open && "rotate-180")} aria-hidden />
          </button>
        </div>
      )}
      {shown ? (
        <div className="reveal-in mt-2 flex flex-col gap-3">
          <div className="flex items-start gap-3">
            <FolderDown className="mt-px size-4 shrink-0 text-muted-foreground" aria-hidden />
            <div className="min-w-0 flex-1">
              <p className="text-[13px] text-foreground">
                {c.destination} <span className="text-[12px] text-faint">{c.destinationHint}</span>
              </p>
              <p className="numeric mt-0.5 truncate text-[12px] leading-relaxed text-muted-foreground select-text" title={destination}>
                {destination}
              </p>
            </div>
            <Button size="sm" variant="ghost" className="-mr-2.5" onClick={onPick} disabled={list.disabled}>
              <FolderInput />
              {t.common.change}
            </Button>
          </div>
          <FileList files={preview.files} total={total} content={preview.content} {...list} />
        </div>
      ) : null}
    </div>
  );
}

/** What can be left out stands first: that is what the list is opened for. A film's files stand by what they are. */
function FileList({ files, total, content, selectable, left, onLeft, missed, automatic, disabled }: ListProps & { files: readonly TorrentPreviewFile[]; total: number; content: FilmContent | null }) {
  const c = useT().torrent.confirm;
  const media = content === "video" ? mediaGroups(files) : null;
  const videos = media?.find((group) => group.role === "episode")?.rows.map((row) => row.file.path) ?? [];
  const rows = files.map((file, index) => ({ name: file.path, bytes: file.bytes, indices: [index], role: fileRole(file.path), language: languageOf(file.path) }));
  const mayGo = (role: FileRole) => selectable && (role === "optional" || role === "selective");
  const extra = rows.filter((r) => mayGo(r.role));
  const languages = extra.some((r) => r.language !== null);
  const toggle = (indices: readonly number[]) => {
    const back = indices.some((index) => left.has(index));
    onLeft(new Set(back ? [...left].filter((index) => !indices.includes(index)) : [...left, ...indices]));
  };
  const flaw = missed === null ? null : missed.kind === "everything" ? c.nothing : missed.kind === "languages" ? c.noLanguage : c.lacks(missed.paths[0] ?? "", missed.paths.length, automatic);
  const advice =
    !selectable
      ? content === "disc" && files.length >= total
        ? c.media.whole
        : c.noSelection
      : content === "disc"
        ? c.media.discs
        : content === "video"
          ? files.length > 1
            ? c.media.hint
            : null
          : extra.length === 0
            ? c.noExtras
            : languages
              ? c.extrasWithLanguages
              : c.extrasHint;
  return (
    <div className="flex flex-col gap-1.5">
      {/* One place for the advice and for the warning that takes over from it: a tick moves nothing. Two lines fit. */}
      <div className="flex min-h-10 items-center justify-between gap-3 pl-7">
        {flaw !== null ? (
          <p role="status" className="line-clamp-2 min-w-0 text-[12px] leading-relaxed break-words text-warning" title={flaw}>
            <TriangleAlert className="mr-1.5 inline size-3.5 align-[-2px]" aria-hidden />
            {flaw}
          </p>
        ) : (
          <p className="min-w-0 text-[12px] leading-relaxed text-muted-foreground">{advice}</p>
        )}
        {selectable ? (
          <Button size="sm" variant="ghost" className="-mr-2.5" onClick={() => onLeft(left.size === 0 ? new Set(files.keys()) : new Set())} disabled={disabled}>
            {left.size === 0 ? <ListX /> : <ListChecks />}
            {left.size === 0 ? c.clearSelection : c.selectAll}
          </Button>
        ) : null}
      </div>
      <div className="overflow-hidden rounded-xl border border-hairline bg-canvas">
        {media !== null ? (
          media.map(({ role, rows }) => (
            <Group
              key={role}
              title={role === "episode" ? c.media[videosAre(videos)](rows.length) : c.media[role]}
              rows={rows.map(({ file, index }) => ({ name: file.path, bytes: file.bytes, indices: [index], language: role === "subtitle" ? subtitleLanguage(file.path, videos) : null }))}
              left={left}
              onToggle={selectable ? toggle : null}
              disabled={disabled}
            />
          ))
        ) : content === "disc" && selectable ? (
          <Group title={null} rows={discUnits(files).map((unit) => ({ ...unit, language: null }))} left={left} onToggle={toggle} disabled={disabled} />
        ) : (
          <>
            {extra.length > 0 ? <Group title={c.extras} rows={extra} left={left} onToggle={toggle} disabled={disabled} /> : null}
            <Group title={extra.length > 0 ? c.gameFiles : null} rows={rows.filter((r) => !mayGo(r.role))} left={left} onToggle={selectable ? toggle : null} disabled={disabled} />
          </>
        )}
        {total > files.length ? <p className="border-t border-hairline px-4 py-2 text-[12px] text-faint">{c.more(total - files.length)}</p> : null}
      </div>
    </div>
  );
}

function Group({
  title,
  rows,
  left,
  onToggle,
  disabled,
}: {
  title: string | null;
  /** A file, or files that go only together. */
  rows: readonly { name: string; bytes: number; indices: readonly number[]; language: string | null }[];
  left: ReadonlySet<number>;
  /** `null`: nothing can be left out. */
  onToggle: ((indices: readonly number[]) => void) | null;
  disabled: boolean;
}) {
  const c = useT().torrent.confirm;
  const names = new Intl.DisplayNames([intlTag()], { type: "language" });
  return (
    <section className="border-b border-hairline last:border-b-0">
      {title !== null ? <h3 className="px-4 pt-3 pb-1 text-[12px] font-medium text-muted-foreground">{title}</h3> : null}
      <ul aria-label={title ?? c.filesLabel} className={title !== null ? "pb-2" : "py-1.5"}>
        {rows.map(({ name, bytes, indices, language }) => {
          const on = !indices.some((index) => left.has(index));
          return (
            <li key={name}>
              <label className={cn("flex items-center gap-3 px-4 py-1.5 text-[13px]", onToggle && "cursor-pointer hover:bg-highlight")}>
                {onToggle ? (
                  <input type="checkbox" className="size-4 shrink-0 accent-brand" checked={on} onChange={() => onToggle(indices)} disabled={disabled} aria-label={name} />
                ) : (
                  <File className="size-4 shrink-0 text-faint" aria-hidden />
                )}
                <span className={cn("min-w-0 truncate select-text", on ? "text-foreground" : "text-muted-foreground")} title={name}>
                  {name}
                </span>
                {language !== null ? <span className="shrink-0 text-[12px] text-muted-foreground">{names.of(language)}</span> : null}
                <span className="numeric ml-auto shrink-0 text-[12px] text-muted-foreground">{formatSize(bytes)}</span>
              </label>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
