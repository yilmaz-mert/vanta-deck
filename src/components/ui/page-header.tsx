import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

export function PageHeader({
  title,
  description,
  meta,
  actions,
}: {
  title: string;
  description?: string;
  /** Inline badges next to the title. */
  meta?: ReactNode;
  actions?: ReactNode;
}) {
  // With actions the row never wraps: the description gives way on its one
  // line (full text on hover), so nothing below jumps at some width.
  return (
    <header className={cn("flex items-end justify-between gap-x-6", !actions && "flex-wrap gap-y-4")}>
      <div className={cn("min-w-0 max-w-[64ch]", actions && "flex-1")}>
        <div className="flex flex-wrap items-center gap-2.5">
          <h1 className="text-[20px] font-semibold leading-tight tracking-[-0.015em] text-foreground">{title}</h1>
          {meta}
        </div>
        {description ? (
          <p
            className={cn("mt-1.5 text-[13px] leading-relaxed text-muted-foreground", actions && "truncate")}
            onPointerEnter={
              actions
                ? (e) => {
                    const p = e.currentTarget;
                    p.title = p.scrollWidth > p.clientWidth ? description : "";
                  }
                : undefined
            }
          >
            {description}
          </p>
        ) : null}
      </div>
      {actions ? <div className="flex shrink-0 items-center gap-3">{actions}</div> : null}
    </header>
  );
}
