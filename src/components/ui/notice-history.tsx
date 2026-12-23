import { CircleAlert, CircleCheck, Info } from "lucide-react";
import { dateFormat } from "@/i18n";
import { cn } from "@/lib/utils";

type NoticeTone = "success" | "error" | "info";

export interface PastNoticeItem {
  id: number;
  tone: NoticeTone;
  title: string;
  message?: string | undefined;
  action?: { label: string; run: () => void } | undefined;
  at: number;
}

const ICONS = { success: CircleCheck, error: CircleAlert, info: Info } as const;
const ICON_TONE: Record<NoticeTone, string> = {
  success: "text-foreground",
  error: "text-destructive",
  info: "text-muted-foreground",
};

const CLOCK = { hour: "2-digit", minute: "2-digit" } as const;

/** Past notices, newest first; a text too long for its lines is in the tooltip in full. Presentational: the caller owns the list and what "new" means. */
export function NoticeHistoryList({
  items,
  fresh,
  onAction,
  dense = false,
}: {
  items: readonly PastNoticeItem[];
  /** Ids that faded before anyone read them: marked with a dot. */
  fresh: ReadonlySet<number>;
  onAction: (item: PastNoticeItem) => void;
  dense?: boolean;
}) {
  const clock = dateFormat(CLOCK);
  return (
    <ul className="flex flex-col">
      {items.map((item) => {
        const Icon = ICONS[item.tone];
        const isFresh = fresh.has(item.id);
        return (
          <li key={item.id} className={cn("relative flex items-start gap-3 border-b border-hairline last:border-b-0", dense ? "px-4 py-2.5" : "px-4 py-3")}>
            <Icon className={cn("mt-0.5 size-4 shrink-0", ICON_TONE[item.tone])} aria-hidden />
            <div className="min-w-0 flex-1">
              <div className="flex items-baseline gap-3">
                <p className={cn("line-clamp-3 min-w-0 flex-1 text-[13px] break-words", isFresh ? "font-medium text-foreground" : "text-foreground/85")} title={item.title}>
                  {item.title}
                </p>
                <span className="flex shrink-0 items-baseline gap-1.5">
                  {isFresh ? <span aria-hidden className="size-1.5 self-center rounded-full bg-foreground" /> : null}
                  <time className="tabular-nums text-[11px] text-faint" dateTime={new Date(item.at).toISOString()}>
                    {clock.format(item.at)}
                  </time>
                </span>
              </div>
              {item.message ? (
                <p className="mt-0.5 line-clamp-4 text-[12px] leading-relaxed break-words text-muted-foreground" title={item.message}>
                  {item.message}
                </p>
              ) : null}
              {item.action ? (
                <button
                  type="button"
                  onClick={() => onAction(item)}
                  className="-ml-2 mt-1 rounded-md px-2 py-1 text-[12px] font-medium text-foreground outline-none hover:bg-highlight focus-visible:ring-2 focus-visible:ring-ring"
                >
                  {item.action.label}
                </button>
              ) : null}
            </div>
          </li>
        );
      })}
    </ul>
  );
}
