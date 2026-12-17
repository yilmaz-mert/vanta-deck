import type { ReactNode } from "react";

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
  return (
    <header className="flex flex-wrap items-end justify-between gap-x-6 gap-y-4">
      <div className="min-w-0 max-w-[64ch]">
        <div className="flex flex-wrap items-center gap-2.5">
          <h1 className="text-[20px] font-semibold leading-tight tracking-[-0.015em] text-foreground">{title}</h1>
          {meta}
        </div>
        {description ? <p className="mt-1.5 text-[13px] leading-relaxed text-muted-foreground">{description}</p> : null}
      </div>
      {actions ? <div className="flex items-center gap-3">{actions}</div> : null}
    </header>
  );
}
