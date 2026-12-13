import { ChevronDown, ExternalLink, Newspaper, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import { attempt, formatDate } from "@/app/library";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { errorMessage, ipc, type PatchNote, type PatchNotes } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/** Lines shown before an entry is expanded. */
const PREVIEW_LINES = 3;

const relative = new Intl.RelativeTimeFormat("tr", { numeric: "auto" });

function formatRelative(unixSecs: number): string {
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
  const { notes, error, loading, refresh } = usePatchNotes(gameId, title);
  const items = notes?.items ?? [];

  return (
    <Panel className="col-span-12">
      <PanelHeader
        icon={Newspaper}
        title="Güncelleme ve yama notları"
        aside={
          <Button size="sm" variant="ghost" onClick={refresh} disabled={loading}>
            <RefreshCw className={cn(loading && "animate-spin")} aria-hidden />
            Yenile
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
            Steam'e ulaşılamadı; <span className="numeric">{formatDate(notes.fetchedAt)}</span> tarihinde alınan notlar
            gösteriliyor.
          </p>
        ) : null}
        {notes === null ? (
          loading ? <p className="text-[13px] text-muted-foreground">Yama notları alınıyor…</p> : null
        ) : items.length === 0 ? (
          <p className="text-[13px] text-muted-foreground">Bu oyun için Steam yama akışı bulunamadı.</p>
        ) : (
          <ul className="grid items-start gap-3 @6xl:grid-cols-2">
            {items.map((note) => (
              <NoteCard key={note.id} gameId={gameId} note={note} />
            ))}
          </ul>
        )}
      </div>
    </Panel>
  );
}

function NoteCard({ gameId, note }: { gameId: string; note: PatchNote }) {
  const [open, setOpen] = useState(false);
  const expandable = note.lines.length > PREVIEW_LINES || note.lines.some((l) => l.length > 160);
  const lines = open ? note.lines : note.lines.slice(0, PREVIEW_LINES);

  return (
    <li className="rounded-xl border border-hairline bg-canvas px-4 py-3">
      <h3 className="text-[14px] leading-snug font-medium text-pretty text-foreground select-text">{note.title}</h3>
      <p className="mt-1 text-[12px] text-faint">
        {formatRelative(note.publishedAt)}, <span className="numeric">{formatDate(note.publishedAt)}</span>
      </p>
      {lines.length > 0 ? (
        <div className="mt-2 max-w-[80ch] space-y-1 text-[13px] leading-relaxed text-muted-foreground select-text">
          {lines.map((line, i) => (
            <p key={i} className={cn("break-words", !open && expandable && "line-clamp-2")}>
              {line}
            </p>
          ))}
        </div>
      ) : null}
      <div className="mt-2 -ml-2.5 flex flex-wrap gap-1">
        {expandable ? (
          <Button size="sm" variant="ghost" aria-expanded={open} onClick={() => setOpen(!open)}>
            <ChevronDown className={cn("transition-transform", open && "rotate-180")} aria-hidden />
            {open ? "Daralt" : "Devamını göster"}
          </Button>
        ) : null}
        {note.url ? (
          <Button
            size="sm"
            variant="ghost"
            onClick={() => void attempt("Sayfa açılamadı", () => ipc.library.openPatchNote(gameId, note.id))}
          >
            <ExternalLink aria-hidden />
            Tarayıcıda aç
          </Button>
        ) : null}
      </div>
    </li>
  );
}
