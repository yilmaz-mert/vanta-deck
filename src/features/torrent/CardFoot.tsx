import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/** The page's one filled button is as wide as the quiet one it stands for (which has a border): the fill comes and goes, nothing else does. */
export const FILLED = "border border-transparent";

/**
 * The last lines of a finished download's card: how it stands, then what to do
 * about it. One button stands beside the text; `stacked`, the buttons have a
 * line of their own, which keeps its room without any.
 */
export function CardFoot({
  icon,
  title,
  warning = false,
  stacked = false,
  actions,
  children,
}: {
  icon: ReactNode;
  title?: string | undefined;
  warning?: boolean;
  stacked?: boolean;
  actions?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className={cn("flex min-w-0 pt-3 text-[12px] leading-relaxed", stacked ? "flex-1 flex-col gap-2.5" : "mt-auto items-center gap-3")}>
      <p className={cn("flex min-w-0 items-start gap-1.5", !stacked && "flex-1", warning ? "text-warning" : "text-muted-foreground")} title={title}>
        <span className="mt-[3px] shrink-0 [&_svg]:size-3.5">{icon}</span>
        <span className="min-w-0 text-pretty">{children}</span>
      </p>
      <span className={cn("ml-auto flex min-h-8 shrink-0 items-center gap-1.5", stacked && "mt-auto")}>{actions}</span>
    </div>
  );
}
