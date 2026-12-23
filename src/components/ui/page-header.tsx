import type { ReactNode } from "react";

/** One row of the same height on every page, with buttons or without: with `mt-6` below it, all pages start at the same place. */
export function PageHeader({ title, actions }: { title: string; actions?: ReactNode }) {
  return (
    <header className="flex h-9 shrink-0 items-center justify-between gap-x-6">
      <h1 className="min-w-0 truncate text-[20px] font-semibold leading-tight tracking-[-0.015em] text-foreground">{title}</h1>
      {actions ? <div className="flex shrink-0 items-center gap-3">{actions}</div> : null}
    </header>
  );
}
