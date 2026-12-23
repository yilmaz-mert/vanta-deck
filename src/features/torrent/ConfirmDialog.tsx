import { CircleAlert, File, FolderInput, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { closeConfirm, confirmDownload, formatSize, useTorrents } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import {
  type DestinationSpace,
  dialogs,
  errorMessage,
  failureText,
  IpcCallError,
  ipc,
  type TorrentInspectUpdate,
  type TorrentPreview,
} from "@/lib/tauri";
import { AutoInstallSection, useAutoInstallChoice } from "./AutoInstallParts";
import { missingBytes } from "./space-check";

/**
 * The one place a download can start: shows what a torrent holds, where it
 * goes and whether it fits there, and adds it only when the user presses
 * İndir — with "Bitince kur" when its switch is on. Mounted once by the shell.
 */
export function ConfirmDialog() {
  const confirm = useTorrents((s) => s.confirm);
  return (
    <Dialog open={confirm !== null} onOpenChange={(open) => (open ? undefined : closeConfirm())}>
      {confirm ? <ConfirmContent key={confirm.id} update={confirm} /> : null}
    </Dialog>
  );
}

function ConfirmContent({ update }: { update: TorrentInspectUpdate }) {
  const t = useT();
  switch (update.state) {
    case "resolving":
      return (
        <DialogContent title={t.torrent.confirm.resolving} description={update.title} size="sm">
          <DialogBody>
            <p className="flex items-start gap-3 text-[13px] leading-relaxed text-muted-foreground" role="status">
              <VantaLoader size={16} className="mt-0.5 shrink-0" />
              {t.torrent.confirm.resolvingBody}
            </p>
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button variant="ghost" onClick={closeConfirm}>{t.torrent.confirm.cancel}</Button>
          </DialogFooter>
        </DialogContent>
      );
    case "failed":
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
    case "ready":
      return <ReadyContent preview={update.preview} />;
  }
}

type Room = { state: "reading" } | { state: "known"; space: DestinationSpace } | { state: "refused"; message: string };

/**
 * The room where the download would go (`null` = the settings' folder). Read
 * again when the window comes back: the user may just have made some.
 */
function useRoom(destination: string | null): Room {
  const [room, setRoom] = useState<Room>({ state: "reading" });
  useEffect(() => {
    let gone = false;
    const read = () => {
      ipc.torrents
        .destinationSpace(destination)
        .then((space) => {
          if (!gone) setRoom({ state: "known", space });
        })
        .catch((e: unknown) => {
          if (gone) return;
          // A folder downloads may not go to; any other failure only leaves the figure out.
          const refused = e instanceof IpcCallError && e.kind === "invalidInput";
          setRoom(refused ? { state: "refused", message: errorMessage(e) } : { state: "known", space: { freeBytes: null, pendingBytes: 0 } });
        });
    };
    setRoom({ state: "reading" });
    read();
    window.addEventListener("focus", read);
    return () => {
      gone = true;
      window.removeEventListener("focus", read);
    };
  }, [destination]);
  return room;
}

function Figure({ label, title, children }: { label: string; title?: string; children: ReactNode }) {
  return (
    <div className="min-w-0" title={title}>
      <dt className="truncate text-[12px] text-faint">{label}</dt>
      <dd className="numeric mt-1 truncate text-[13px] text-foreground">{children}</dd>
    </div>
  );
}

function ReadyContent({ preview }: { preview: TorrentPreview }) {
  const t = useT();
  const c = t.torrent.confirm;
  const adding = useTorrents((s) => s.adding);
  const [destination, setDestination] = useState<string | null>(null);
  const more = preview.fileCount - preview.files.length;
  // Only a fully listed torrent can be picked from; a longer one downloads whole.
  const selectable = more <= 0;
  const [selected, setSelected] = useState<ReadonlySet<number>>(() => new Set(preview.files.keys()));
  const selectedBytes = preview.files.reduce((sum, f, i) => (selected.has(i) ? sum + f.bytes : sum), 0);
  const selectedCount = selectable ? selected.size : preview.fileCount;
  const allSelected = selected.size === preview.files.length;
  const room = useRoom(destination);
  const space = room.state === "known" ? room.space : null;
  const needed = selectable ? selectedBytes : preview.totalBytes;
  const missing = space ? missingBytes(space, needed) : 0;
  const auto = useAutoInstallChoice();

  const toggle = (index: number) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (!next.delete(index)) next.add(index);
      return next;
    });
  const toggleAll = () => setSelected(allSelected ? new Set() : new Set(preview.files.keys()));

  const pick = async () => {
    const picked = await dialogs.pickFolder(t.torrent.disk.pickFolder);
    if (picked) setDestination(picked);
  };

  return (
    // The line above the list says how many files and how much; the header only names the torrent.
    <DialogContent title={preview.name} size="md" resizes>
      <DialogBody className="flex flex-col gap-4">
        <div className="flex items-center justify-between gap-3">
          <p className="tabular-nums text-[12px] text-muted-foreground" role="status">
            {selectable ? (
              <Rich text={c.selected(selectedCount, preview.fileCount, "{size}")} values={{ size: <span className="numeric">{formatSize(selectedBytes)}</span> }} />
            ) : (
              <Rich text={c.all("{size}")} values={{ size: <span className="numeric">{formatSize(preview.totalBytes)}</span> }} />
            )}
          </p>
          {selectable ? (
            <Button size="sm" variant="ghost" onClick={toggleAll} disabled={adding}>
              {allSelected ? c.clearSelection : c.selectAll}
            </Button>
          ) : null}
        </div>
        <ul aria-label={c.filesLabel} className="-mt-2 max-h-[260px] shrink-0 overflow-y-auto rounded-lg border border-hairline bg-canvas">
          {preview.files.map((f, i) => (
            <li key={f.path} className="border-b border-hairline last:border-b-0">
              <label className="flex cursor-pointer items-center gap-3 px-3 py-2 text-[13px]">
                {selectable ? (
                  <input
                    type="checkbox"
                    className="size-4 shrink-0 accent-brand"
                    checked={selected.has(i)}
                    onChange={() => toggle(i)}
                    disabled={adding}
                    aria-label={f.path}
                  />
                ) : (
                  <File className="size-4 shrink-0 text-faint" aria-hidden />
                )}
                <span className="min-w-0 flex-1 truncate text-foreground select-text" title={f.path}>
                  {f.path}
                </span>
                <span className="numeric shrink-0 text-muted-foreground">{formatSize(f.bytes)}</span>
              </label>
            </li>
          ))}
          {more > 0 ? (
            <li className="px-3 py-2 text-[12px] text-faint">
              <Rich text={c.more(more)} values={{ count: <span className="tabular-nums">{more}</span> }} />
            </li>
          ) : null}
        </ul>
        {!selectable ? (
          <p className="-mt-2 text-[12px] leading-relaxed text-faint">
            {c.noSelection}
          </p>
        ) : null}

        <div>
          <p className="text-[12px] font-medium text-muted-foreground">{c.destination}</p>
          <div className="mt-1.5 flex items-center gap-2">
            <span className="numeric min-w-0 flex-1 truncate text-[13px] text-foreground select-text" title={destination ?? preview.destination}>
              {destination ?? preview.destination}
            </span>
            <Button size="sm" variant="ghost" onClick={() => void pick()} disabled={adding}>
              <FolderInput />
              {t.common.change}
            </Button>
          </div>
          {room.state === "refused" ? (
            <p role="alert" className="mt-1 flex items-start gap-1.5 text-[12px] leading-relaxed text-destructive">
              <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
              {room.message}
            </p>
          ) : (
            <p className="mt-1 text-[12px] leading-relaxed text-faint">
              {c.destinationHint}
            </p>
          )}
          <dl className="mt-3 grid grid-cols-3 gap-3 rounded-xl border border-hairline bg-canvas px-4 py-3">
            <Figure label={c.freeSpace}>
              {room.state === "reading" ? "…" : room.state === "refused" ? "—" : room.space.freeBytes === null ? <span className="font-sans">{c.freeUnknown}</span> : formatSize(room.space.freeBytes)}
            </Figure>
            <Figure label={c.toDownload}>{formatSize(needed)}</Figure>
            {space !== null && space.pendingBytes > 0 ? (
              <Figure label={c.pending} title={c.pendingHint}>
                {formatSize(space.pendingBytes)}
              </Figure>
            ) : null}
          </dl>
          {missing > 0 ? (
            <p
              role="status"
              className="mt-3 flex items-start gap-2.5 rounded-xl border border-warning/40 bg-warning/10 px-4 py-3 text-[13px] leading-relaxed text-foreground tabular-nums"
            >
              <TriangleAlert className="mt-0.5 size-4 shrink-0 text-warning" aria-hidden />
              {c.tooSmall(formatSize(missing))}
            </p>
          ) : null}
        </div>
        <AutoInstallSection choice={auto} setupBytes={needed} disabled={adding} />
      </DialogBody>
      <DialogFooter>
        <p className="mr-auto min-w-0 text-[12px] text-faint">{c.untilConfirmed}</p>
        <Button variant="ghost" onClick={closeConfirm} disabled={adding}>
          {t.common.cancel}
        </Button>
        <Button
          variant="primary"
          onClick={() => void confirmDownload(destination, selectable ? [...selected].sort((a, b) => a - b) : null, auto.plan)}
          disabled={adding || selectedCount === 0 || room.state !== "known" || auto.blocked}
        >
          {adding ? <VantaLoader tone="mono" /> : null}
          {missing > 0 ? c.downloadAnyway : c.download}
        </Button>
      </DialogFooter>
    </DialogContent>
  );
}
