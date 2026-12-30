import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { InkArt, type InkName } from "@/components/brand/InkArt";
import { cn } from "@/lib/utils";

/**
 * An empty area that tells the user what will appear here and how to get there. A page that is
 * simply empty gets its brush drawing (`art`); something that went wrong keeps its icon. `picture`
 * stands in the drawing's place when it is more than a drawing.
 */
export function EmptyState({
  icon: Icon,
  art,
  picture,
  title,
  description,
  children,
  className,
}: {
  icon: LucideIcon;
  art?: InkName | undefined;
  picture?: ReactNode;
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
      {picture !== undefined ? (
        picture
      ) : art ? (
        <InkArt name={art} settle width={art === "ensoOpen" ? 104 : art === "errorBlot" ? 132 : undefined} className="text-faint" />
      ) : (
        <div className="grid size-11 place-items-center rounded-xl border border-hairline bg-surface">
          <Icon className="size-5 text-muted-foreground" strokeWidth={1.75} aria-hidden />
        </div>
      )}
      <h2 className="font-signature mt-4 text-[20px] font-semibold tracking-[-0.01em] text-foreground">{title}</h2>
      <p className="mt-1.5 max-w-[50ch] text-[13px] leading-relaxed text-muted-foreground">{description}</p>
      {children}
    </div>
  );
}
