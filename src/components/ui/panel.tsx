import type { LucideIcon } from "lucide-react";
import type { ComponentProps, ReactNode } from "react";
import { cn } from "@/lib/utils";

/** Bento surface: card colour + 1px hairline, no shadow. */
export function Panel({ className, ...props }: ComponentProps<"section">) {
  return (
    <section
      className={cn("relative flex min-w-0 flex-col rounded-[14px] border border-hairline bg-surface", className)}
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
  icon: LucideIcon;
  title: string;
  aside?: ReactNode;
  className?: string;
}) {
  return (
    <header className={cn("flex min-h-12 items-center gap-2.5 px-5 pt-4 pb-1", className)}>
      <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden />
      <h2 className="text-[13px] font-medium text-foreground">{title}</h2>
      {aside ? <div className="ml-auto flex items-center">{aside}</div> : null}
    </header>
  );
}
