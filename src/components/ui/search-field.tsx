import { Search, X } from "lucide-react";
import { type ComponentProps, type ReactNode, useRef } from "react";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";
import { Input } from "./input";

/**
 * The app's one search box: the glass, the words, what was found (`aside`), and a cross that stands
 * there while there is something to clear. The cross has its own room, so nothing moves when it comes.
 */
export function SearchField({
  label,
  value,
  onChange,
  size = "md",
  aside,
  className,
  ...props
}: Omit<ComponentProps<typeof Input>, "type" | "value" | "onChange" | "size"> & {
  label: string;
  value: string;
  onChange: (value: string) => void;
  /** `sm`: in a card's header or a sidebar. */
  size?: "md" | "sm";
  /** How many were found; only where the box is wide. */
  aside?: ReactNode;
}) {
  const t = useT().common;
  const input = useRef<HTMLInputElement>(null);
  const small = size === "sm";
  return (
    <div className={cn("relative min-w-0", className)}>
      <Search className={cn("pointer-events-none absolute top-1/2 -translate-y-1/2 text-faint", small ? "left-2.5 size-3.5" : "left-3 size-4")} aria-hidden />
      <Input
        ref={input}
        type="search"
        aria-label={label}
        placeholder={label}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        spellCheck={false}
        autoComplete="off"
        // Its own cross stands below: Chromium's would float in front of the count.
        className={cn("[&::-webkit-search-cancel-button]:appearance-none", small ? "h-8 pr-8 pl-8" : "pr-9 pl-9", aside !== undefined && "@2xl:pr-36")}
        {...props}
      />
      {aside === undefined ? null : (
        <span aria-live="polite" className="pointer-events-none absolute top-1/2 right-9 hidden -translate-y-1/2 text-[12px] text-faint @2xl:block">
          {aside}
        </span>
      )}
      {value === "" || props.disabled ? null : (
        <button
          type="button"
          aria-label={t.clearSearch}
          title={t.clearSearch}
          onClick={() => {
            onChange("");
            input.current?.focus();
          }}
          className="absolute top-1/2 right-1.5 grid size-6 -translate-y-1/2 place-items-center rounded-sm text-faint outline-none transition-colors duration-150 hover:bg-control-hover hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
        >
          <X className="size-3.5" aria-hidden />
        </button>
      )}
    </div>
  );
}
