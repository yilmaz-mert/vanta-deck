import { AnimatePresence, motion } from "framer-motion";
import { CircleAlert, CircleCheck, Info, X } from "lucide-react";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";
import { DUR, EASE_OUT } from "@/lib/motion";

type NoticeTone = "success" | "error" | "info";

export interface NoticeItem {
  id: number;
  tone: NoticeTone;
  title: string;
  message?: string | undefined;
  /** Short points under the title (the "while you played" summary). */
  lines?: readonly string[] | undefined;
  /** A tail after the message in the numeric face ("1 sa 12 dk"). */
  aside?: string | undefined;
  /** One button under the text; pressing it also closes the notice. */
  action?: { label: string; run: () => void } | undefined;
}

const ICONS = { success: CircleCheck, error: CircleAlert, info: Info } as const;
const ICON_TONE: Record<NoticeTone, string> = {
  success: "text-foreground",
  error: "text-destructive",
  info: "text-muted-foreground",
};

/** Bottom-right stack of transient notices (toasts). Presentational: the caller owns the list. */
export function NoticeStack({
  notices,
  onDismiss,
  className,
}: {
  notices: readonly NoticeItem[];
  onDismiss: (id: number) => void;
  className?: string;
}) {
  const t = useT();
  return (
    <div
      aria-live="polite"
      data-beside-dialog
      className={cn("pointer-events-none fixed right-4 bottom-4 z-[60] flex w-[min(360px,calc(100vw-32px))] flex-col gap-2", className)}
    >
      {/* popLayout: a closing notice leaves its place at once, the others move up with it. */}
      <AnimatePresence initial={false} mode="popLayout">
        {notices.map((notice) => {
          const Icon = ICONS[notice.tone];
          return (
            <motion.div
              key={notice.id}
              // Its timer waits while it is pointed at or focused (`app/notices.ts`).
              data-notice={notice.id}
              layout
              initial={{ opacity: 0, y: 8 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, transition: { duration: 0.12 } }}
              transition={{ duration: DUR.base, ease: EASE_OUT }}
              role={notice.tone === "error" ? "alert" : "status"}
              className="pointer-events-auto flex items-start gap-3 rounded-xl border border-card-border bg-popover p-3.5 shadow-[inset_0_1px_0_var(--card-rim),var(--shadow-float)]"
            >
              <Icon className={cn("mt-0.5 size-4 shrink-0", ICON_TONE[notice.tone])} aria-hidden />
              <div className="min-w-0 flex-1">
                <p className="text-[13px] font-medium break-words text-foreground">{notice.title}</p>
                {notice.message || notice.aside ? (
                  <p className="mt-0.5 text-[12px] leading-relaxed break-words text-muted-foreground">
                    {notice.message}
                    {notice.message && notice.aside ? " · " : null}
                    {notice.aside ? <span className="numeric">{notice.aside}</span> : null}
                  </p>
                ) : null}
                {notice.lines?.length ? (
                  <ul className="mt-1.5 flex flex-col gap-1">
                    {notice.lines.map((line) => (
                      <li key={line} className="flex gap-2 text-[12px] leading-snug text-muted-foreground">
                        <span aria-hidden className="mt-[7px] size-1 shrink-0 rounded-full bg-faint" />
                        <span className="min-w-0 break-words">{line}</span>
                      </li>
                    ))}
                  </ul>
                ) : null}
                {notice.action ? (
                  <button
                    type="button"
                    onClick={() => {
                      notice.action?.run();
                      onDismiss(notice.id);
                    }}
                    className="-ml-2 mt-1.5 rounded-md px-2 py-1 text-[12px] font-medium text-foreground outline-none hover:bg-highlight focus-visible:ring-2 focus-visible:ring-ring"
                  >
                    {notice.action.label}
                  </button>
                ) : null}
              </div>
              <button
                type="button"
                aria-label={t.common.dismissNotice}
                onClick={() => onDismiss(notice.id)}
                className="-mt-1 -mr-1 grid size-7 shrink-0 place-items-center rounded-md text-faint outline-none hover:bg-highlight hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
              >
                <X className="size-3.5" aria-hidden />
              </button>
            </motion.div>
          );
        })}
      </AnimatePresence>
    </div>
  );
}
