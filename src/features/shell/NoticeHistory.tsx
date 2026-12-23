import { useEffect, useState } from "react";
import { HISTORY_LIMIT, type PastNotice, useNotices } from "@/app/notices";
import { unseen as unseenOf } from "@/app/notice-log";
import { InkArt } from "@/components/brand/InkArt";
import { Button } from "@/components/ui/button";
import { NoticeHistoryList, type PastNoticeItem } from "@/components/ui/notice-history";
import { Popover, PopoverContent, PopoverTitle, PopoverTrigger } from "@/components/ui/popover";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";

/**
 * The title bar's word about notices that faded unread ("3 bildirim"), left of
 * the update chip. Nothing until a notice has been shown; after the list was
 * read it stays quiet (no border) so the history can be opened again. A red dot
 * only when one of the unread is an error.
 */
export function NoticeHistoryChip() {
  const history = useNotices((s) => s.history);
  const showing = useNotices((s) => s.notices);
  const markAllSeen = useNotices((s) => s.markAllSeen);
  const t = useT().shell.history;
  const [open, setOpen] = useState(false);
  // What was new when the list opened keeps its dot until it closes.
  const [fresh, setFresh] = useState<ReadonlySet<number>>(new Set());
  const asked = useNotices((s) => s.historyAsked);

  // The summary's "See all" opens the list here, where it always opens.
  useEffect(() => {
    if (asked === 0) return;
    const now = useNotices.getState();
    setFresh(new Set(unseenOf(now.history, now.notices).map((n) => n.id)));
    now.markAllSeen();
    setOpen(true);
  }, [asked]);

  if (history.length === 0) return null;
  const unseen = unseenOf(history, showing);
  // While the list is open the chip keeps what it said: the panel's anchor must not move.
  const shown = open ? history.filter((n) => fresh.has(n.id)) : unseen;
  const quiet = shown.length === 0;
  const error = shown.some((n) => n.tone === "error");

  const onOpenChange = (next: boolean) => {
    if (next) {
      setFresh(new Set(unseen.map((n) => n.id)));
      markAllSeen();
    }
    setOpen(next);
  };

  return (
    <Popover open={open} onOpenChange={onOpenChange}>
      <PopoverTrigger asChild>
        <button
          type="button"
          aria-label={quiet ? t.quietLabel : t.unreadLabel(shown.length)}
          className={cn(
            "mr-1 flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-md border px-2.5 text-[12px] font-medium outline-none transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-ring",
            quiet
              ? "border-transparent text-faint hover:bg-elevated hover:text-muted-foreground"
              : "border-hairline text-muted-foreground hover:border-hairline-strong hover:bg-elevated hover:text-foreground",
            open && "border-hairline-strong bg-elevated text-foreground",
          )}
        >
          {quiet ? null : <InkArt name="noticeDrop" width={8} className={error ? "text-destructive" : "text-muted-foreground"} />}
          {quiet ? (
            t.quiet
          ) : (
            <>
              <span className="tabular-nums text-foreground">{shown.length}</span>
              {t.unit(shown.length)}
            </>
          )}
        </button>
      </PopoverTrigger>
      <PopoverContent align="end" sideOffset={6} className="flex w-[360px] flex-col overflow-hidden">
        <NoticeList history={history} fresh={fresh} close={() => setOpen(false)} />
      </PopoverContent>
    </Popover>
  );
}

function NoticeList({ history, fresh, close }: { history: PastNotice[]; fresh: ReadonlySet<number>; close: () => void }) {
  const clear = useNotices((s) => s.clearHistory);
  const t = useT().shell.history;
  const newer = history.filter((n) => fresh.has(n.id));
  const older = history.filter((n) => !fresh.has(n.id));
  const act = (item: PastNoticeItem) => {
    item.action?.run();
    close();
  };
  return (
    <>
      <header className="flex items-center gap-2 border-b border-hairline py-2.5 pr-2 pl-4">
        <PopoverTitle className="text-[13px] font-semibold text-foreground">{t.title}</PopoverTitle>
        <span className="tabular-nums text-[12px] text-faint">{history.length}</span>
        <Button
          size="sm"
          variant="ghost"
          className="ml-auto h-7 px-2 text-[12px]"
          onClick={() => {
            clear();
            close();
          }}
        >
          {t.clear}
        </Button>
      </header>
      <div className="max-h-[min(420px,calc(100vh-140px))] overflow-y-auto overscroll-contain">
        {newer.length > 0 ? (
          <>
            <p className="px-4 pt-2.5 pb-0.5 text-[11px] font-medium text-faint">{t.unread}</p>
            <NoticeHistoryList items={newer} fresh={fresh} onAction={act} />
          </>
        ) : null}
        {older.length > 0 ? (
          <>
            {newer.length > 0 ? <p className="border-t border-hairline px-4 pt-2.5 pb-0.5 text-[11px] font-medium text-faint">{t.earlier}</p> : null}
            <NoticeHistoryList items={older} fresh={fresh} onAction={act} />
          </>
        ) : null}
      </div>
      <footer className="border-t border-hairline px-4 py-2 text-[11px] text-faint">{t.kept(HISTORY_LIMIT)}</footer>
    </>
  );
}
