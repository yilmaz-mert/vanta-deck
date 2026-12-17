import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/** An empty area that tells the user what will appear here and how to get there. */
export function EmptyState({
  icon: Icon,
  title,
  description,
  children,
  className,
}: {
  icon: LucideIcon;
  title: string;
  description: string;
  children?: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cn(
        "flex flex-col items-center justify-center rounded-[14px] border border-dashed border-hairline-strong px-6 py-16 text-center",
        className,
      )}
    >
      <div className="grid size-11 place-items-center rounded-xl border border-hairline bg-surface">
        <Icon className="size-5 text-muted-foreground" strokeWidth={1.75} aria-hidden />
      </div>
      <h2 className="mt-4 text-[15px] font-semibold tracking-[-0.01em] text-foreground">{title}</h2>
      <p className="mt-1.5 max-w-[50ch] text-[13px] leading-relaxed text-muted-foreground">{description}</p>
      {children}
    </div>
  );
}
