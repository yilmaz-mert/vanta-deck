import { type KeyboardEvent, type ReactNode, useRef } from "react";
import { cn } from "@/lib/utils";
import { Button } from "./button";

export interface StripTab<T extends string> {
  id: T;
  label: string;
  badge?: ReactNode;
}

/** The look of a tab's live badge; add a border and background tone. */
export const TAB_BADGE = "inline-flex h-5 items-center rounded-md px-1.5 text-[11px] font-medium";

/**
 * Underline tabs under a page title (Linear / Vercel style): the sections on
 * the left with their badges, the current section's actions on the right end
 * of the same strip. Always one line; arrow keys move between tabs. The
 * panel it controls has the id `<idPrefix>-panel` and is labelled by
 * `<idPrefix>-tab-<id>`.
 */
export function TabStrip<T extends string>({
  idPrefix,
  label,
  tabs,
  value,
  onChange,
  children,
}: {
  idPrefix: string;
  label: string;
  tabs: ReadonlyArray<StripTab<T>>;
  value: T;
  onChange: (id: T) => void;
  /** Actions of the current tab ({@link StripAction}). */
  children?: ReactNode;
}) {
  const refs = useRef(new Map<T, HTMLButtonElement>());

  const move = (e: KeyboardEvent, from: number) => {
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (step === 0) return;
    e.preventDefault();
    const next = tabs[(from + step + tabs.length) % tabs.length];
    if (next) {
      onChange(next.id);
      refs.current.get(next.id)?.focus();
    }
  };

  return (
    <div className="mt-6 flex items-end justify-between gap-x-4 border-b border-hairline">
      <div role="tablist" aria-label={label} className="-mb-px flex items-end gap-1">
        {tabs.map((tab, i) => {
          const active = value === tab.id;
          return (
            <button
              key={tab.id}
              ref={(el) => {
                if (el) refs.current.set(tab.id, el);
                else refs.current.delete(tab.id);
              }}
              type="button"
              role="tab"
              id={`${idPrefix}-tab-${tab.id}`}
              aria-selected={active}
              aria-controls={`${idPrefix}-panel`}
              tabIndex={active ? 0 : -1}
              onClick={() => onChange(tab.id)}
              onKeyDown={(e) => move(e, i)}
              className={cn(
                "inline-flex h-10 shrink-0 items-center gap-2 border-b-2 px-3 text-[13px] font-medium whitespace-nowrap outline-none transition-colors duration-150 focus-visible:rounded-md focus-visible:ring-2 focus-visible:ring-ring",
                active ? "border-brand text-foreground" : "border-transparent text-muted-foreground hover:text-foreground",
              )}
            >
              {tab.label}
              {tab.badge}
            </button>
          );
        })}
      </div>
      <div className="flex h-10 shrink-0 items-center gap-1 pb-1">{children}</div>
    </div>
  );
}

/** A button of the strip: icon and label, only the icon (label on hover) where the strip is narrow. */
export function StripAction({
  label,
  variant,
  disabled = false,
  onClick,
  children,
}: {
  label: string;
  variant: "ghost" | "secondary";
  disabled?: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <Button size="sm" variant={variant} disabled={disabled} aria-label={label} title={label} onClick={onClick}>
      {children}
      <span className="hidden @3xl:inline">{label}</span>
    </Button>
  );
}
