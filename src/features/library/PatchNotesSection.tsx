import { ChevronDown, ExternalLink, Newspaper, Play, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { attemptDone, formatDate } from "@/app/library";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { getT, relativeFormat, useT } from "@/i18n";
import { Rich } from "@/i18n/rich";
import { errorMessage, ipc, type PatchBlock, type PatchNote, type PatchNotes } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { Lightbox, VideoModal } from "./MediaViewer";

/** Lines shown before an entry is expanded. */
const PREVIEW_LINES = 3;

function formatRelative(unixSecs: number): string {
  const relative = relativeFormat();
  const days = Math.floor((Date.now() / 1000 - unixSecs) / 86_400);
  if (days < 30) return relative.format(-Math.max(0, days), "day");
  if (days < 365) return relative.format(-Math.floor(days / 30), "month");
  return relative.format(-Math.floor(days / 365), "year");
}

/** The notes of one game; a newer request always wins over an older one. */
function usePatchNotes(gameId: string, title: string) {
  const [request, setRequest] = useState({ n: 0, force: false });
  const [notes, setNotes] = useState<PatchNotes | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    ipc.library
      .patchNotes(gameId, request.force)
      .then((result) => {
        if (cancelled) return;
        setNotes(result);
        setError(null);
      })
      .catch((err: unknown) => !cancelled && setError(errorMessage(err)))
      .finally(() => !cancelled && setLoading(false));
    return () => {
      cancelled = true;
    };
  }, [gameId, title, request]);

  const refresh = () => setRequest((r) => ({ n: r.n + 1, force: true }));
  return { notes, error, loading, refresh };
}

/** Steam patch notes under the game detail; spans its 12-column grid. */
export function PatchNotesSection({ gameId, title }: { gameId: string; title: string }) {
  const p = useT().library.patches;
  const { notes, error, loading, refresh } = usePatchNotes(gameId, title);
  const items = notes?.items ?? [];

  return (
    <Panel className="col-span-12">
      <PanelHeader
        icon={Newspaper}
        title={p.title}
        aside={
          <Button size="sm" variant="ghost" onClick={refresh} disabled={loading}>
            <RefreshCw className={cn(loading && "animate-spin")} aria-hidden />
            {p.refresh}
          </Button>
        }
      />
      <div className="px-5 pt-2 pb-5">
        {error ? (
          <p role="alert" className="mb-3 text-[13px] text-destructive">
            {error}
          </p>
        ) : null}
        {notes?.stale && notes.fetchedAt !== null ? (
          <p role="status" className="mb-3 text-[12px] text-muted-foreground">
            <Rich text={p.stale} values={{ date: <span className="numeric">{formatDate(notes.fetchedAt)}</span> }} />
          </p>
        ) : null}
        {notes === null ? (
          loading ? <p className="text-[13px] text-muted-foreground">{p.loading}</p> : null
        ) : items.length === 0 ? (
          <p className="text-[13px] text-muted-foreground">{p.none}</p>
        ) : (
          // One column: cards of different heights leave no holes.
          <ul className="mx-auto flex max-w-[880px] flex-col gap-3">
            {items.map((note) => (
              <NoteCard key={note.id} gameId={gameId} note={note} />
            ))}
          </ul>
        )}
      </div>
    </Panel>
  );
}

type TextBlock = Exclude<PatchBlock, { type: "image" | "youtube" }>;

function isText(block: PatchBlock): block is TextBlock {
  return block.type !== "image" && block.type !== "youtube";
}

function kindOf(title: string): "patch" | "update" | "news" {
  if (/patch|hot-?fix|yama/i.test(title)) return "patch";
  if (/update|güncelleme|version|\bv?\d+\.\d+/i.test(title)) return "update";
  return "news";
}

/** The first `PREVIEW_LINES` lines of a note; a bullet counts as a line. */
function preview(blocks: ReadonlyArray<{ block: TextBlock; index: number }>) {
  const shown: { block: TextBlock; index: number }[] = [];
  let room = PREVIEW_LINES;
  for (const { block, index } of blocks) {
    if (room <= 0) break;
    if (block.type === "bulletList") {
      shown.push({ block: { ...block, items: block.items.slice(0, room) }, index });
      room -= block.items.length;
    } else {
      shown.push({ block, index });
      room -= 1;
    }
  }
  return shown;
}

function NoteCard({ gameId, note }: { gameId: string; note: PatchNote }) {
  const p = useT().library.patches;
  const [open, setOpen] = useState(false);
  /** Index of the picture shown large, or `"video"`; `null` = no viewer. */
  const [viewing, setViewing] = useState<number | "video" | null>(null);
  // The index is what Rust is asked to open, so it is kept through filtering.
  const indexed = note.blocks.map((block, index) => ({ block, index }));
  const text = indexed.filter((b): b is { block: TextBlock; index: number } => isText(b.block));
  const video = indexed.find((b) => b.block.type === "youtube");
  const images = [...new Set(note.blocks.flatMap((b) => (b.type === "image" ? [b.url] : [])))];
  // Two pictures a card at most, the video's thumbnail being one of them.
  const shown = images.slice(0, video ? 1 : 2);
  const lineCount = text.reduce((n, { block }) => n + (block.type === "bulletList" ? block.items.length : 1), 0);
  const long = text.some(({ block }) => (block.type === "paragraph" ? block.text.length > 160 : false));
  const expandable = lineCount > PREVIEW_LINES || long;
  const openLink = (index: number) =>
    void attemptDone(getT().library.notices.pageOpenFailed, () => ipc.library.openPatchLink(gameId, note.id, index));

  return (
    <li className="rounded-xl border border-hairline bg-canvas px-4 py-3">
      <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[12px] text-faint">
        <span className="rounded-md bg-brand/12 px-1.5 py-0.5 font-medium text-brand">{p.kinds[kindOf(note.title)]}</span>
        <span>
          {formatRelative(note.publishedAt)}, <span className="numeric">{formatDate(note.publishedAt)}</span>
        </span>
      </p>
      <h3 className="mt-1.5 text-[14px] leading-snug font-medium text-pretty text-foreground select-text">{note.title}</h3>

      {shown.length > 0 || video ? (
        <div className="mt-2.5 grid grid-cols-2 gap-2 [&>:only-child]:col-span-2">
          {video?.block.type === "youtube" ? (
            <VideoCard thumbnailUrl={video.block.thumbnailUrl} title={note.title} onOpen={() => setViewing("video")} />
          ) : null}
          {shown.map((url, i) => (
            <PreviewImage
              key={url}
              url={url}
              more={i === shown.length - 1 ? images.length - shown.length : 0}
              onOpen={() => setViewing(i)}
            />
          ))}
        </div>
      ) : null}
      {typeof viewing === "number" ? (
        <Lightbox images={images} start={viewing} title={note.title} onClose={() => setViewing(null)} />
      ) : null}
      {viewing === "video" && video?.block.type === "youtube" ? (
        <VideoModal
          videoId={video.block.videoId}
          title={note.title}
          onClose={() => setViewing(null)}
        />
      ) : null}

      {text.length > 0 ? (
        <div className="mt-2 max-w-[80ch] space-y-1.5 text-[13px] leading-relaxed text-muted-foreground select-text">
          {(open ? text : preview(text)).map(({ block, index }) => (
            <Block key={index} block={block} clamp={!open && expandable} onOpen={() => openLink(index)} />
          ))}
        </div>
      ) : null}

      <div className="mt-2 -ml-2.5 flex flex-wrap gap-1">
        {expandable ? (
          <Button size="sm" variant="ghost" aria-expanded={open} onClick={() => setOpen(!open)}>
            <ChevronDown className={cn("transition-transform", open && "rotate-180")} aria-hidden />
            {open ? p.collapse : p.more}
          </Button>
        ) : null}
        {note.url ? (
          <Button
            size="sm"
            variant="ghost"
            onClick={() => void attemptDone(getT().library.notices.pageOpenFailed, () => ipc.library.openPatchNote(gameId, note.id))}
          >
            <ExternalLink aria-hidden />
            {p.openInBrowser}
          </Button>
        ) : null}
      </div>
    </li>
  );
}

function Block({ block, clamp, onOpen }: { block: TextBlock; clamp: boolean; onOpen: () => void }) {
  switch (block.type) {
    case "heading":
      return <h4 className="pt-1 text-[13px] font-semibold text-foreground first:pt-0">{block.text}</h4>;
    case "paragraph":
      return <p className={cn("break-words", clamp && "line-clamp-2")}>{block.text}</p>;
    case "bulletList":
      return (
        <ul className="list-disc space-y-1 pl-4 marker:text-brand">
          {block.items.map((item, i) => (
            <li key={i} className="break-words">
              <span className={cn(clamp && "line-clamp-2")}>{item}</span>
            </li>
          ))}
        </ul>
      );
    case "link":
      return (
        <p>
          <button
            type="button"
            onClick={onOpen}
            title={block.url}
            className="inline-flex max-w-full items-center gap-1.5 rounded text-left text-brand underline-offset-2 outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
          >
            <span className="truncate">{block.text}</span>
            <ExternalLink className="size-3.5 shrink-0" aria-hidden />
          </button>
        </p>
      );
  }
}

/** A picture that cannot be loaded disappears without a trace. */
function PreviewImage({ url, more, onOpen }: { url: string; more: number; onOpen: () => void }) {
  const p = useT().library.patches;
  const [broken, setBroken] = useState(false);
  if (broken) return null;
  return (
    <button
      type="button"
      onClick={onOpen}
      aria-label={more > 0 ? p.enlargeMore(more) : p.enlarge}
      className="relative aspect-video cursor-zoom-in overflow-hidden rounded-lg border border-hairline bg-elevated outline-none focus-visible:ring-2 focus-visible:ring-ring"
    >
      <img
        src={url}
        alt=""
        loading="lazy"
        referrerPolicy="no-referrer"
        onError={() => setBroken(true)}
        className="size-full object-cover"
      />
      {more > 0 ? (
        <span className="numeric absolute right-2 bottom-2 rounded-md bg-black/70 px-1.5 py-0.5 text-[12px] text-white">+{more}</span>
      ) : null}
    </button>
  );
}

function VideoCard({ thumbnailUrl, title, onOpen }: { thumbnailUrl: string; title: string; onOpen: () => void }) {
  const p = useT().library.patches;
  return (
    <button
      type="button"
      onClick={onOpen}
      aria-label={p.playVideoOf(title)}
      title={p.playVideo}
      className="group relative aspect-video overflow-hidden rounded-lg border border-hairline bg-elevated outline-none focus-visible:ring-2 focus-visible:ring-ring"
    >
      <img
        src={thumbnailUrl}
        alt=""
        loading="lazy"
        referrerPolicy="no-referrer"
        onError={(e) => e.currentTarget.classList.add("invisible")}
        className="size-full object-cover"
      />
      <span className="absolute inset-0 grid place-items-center bg-black/30 transition-colors group-hover:bg-black/45">
        <span className="grid size-10 place-items-center rounded-full bg-black/70 text-white">
          <Play className="size-4 fill-current" aria-hidden />
        </span>
      </span>
    </button>
  );
}
