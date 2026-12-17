import type { LucideIcon } from "lucide-react";
import type { ComponentProps, ReactNode } from "react";
import { cn } from "@/lib/utils";

/** 01-A surface: card colour, a 1 px `card-border` and the top inner light (`card-edge`). No glow. For cards that are not a `<section>`, such as list items. */
export const CARD = "card-edge rounded-[14px] border border-card-border bg-surface";

export function Panel({ className, ...props }: ComponentProps<"section">) {
  return (
    <section
      className={cn(CARD, "relative flex min-w-0 flex-col", className)}
      {...props}
    />
  );
}

export function PanelHeader({
  icon: Icon,
  title,
  aside,
  className,
}: {
  /** Only where two panels side by side are told apart by it. */
  icon?: LucideIcon;
  title: string;
  aside?: ReactNode;
  className?: string;
}) {
  return (
    <header className={cn("flex min-h-12 items-center gap-2.5 px-5 pt-4 pb-1", className)}>
      {Icon ? <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden /> : null}
      <h2 className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">{title}</h2>
      {aside ? <div className="ml-auto flex items-center">{aside}</div> : null}
    </header>
  );
}
