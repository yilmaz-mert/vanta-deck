import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

/** Single keyboard key, e.g. <Kbd>K</Kbd>. */
export function Kbd({ className, ...props }: ComponentProps<"kbd">) {
  return (
    <kbd
      className={cn(
        "inline-flex h-5 min-w-5 items-center justify-center rounded-[5px] border border-hairline bg-elevated px-1.5",
        "font-mono text-[11px] font-medium leading-none text-muted-foreground",
        className,
      )}
      {...props}
    />
  );
}

/** A key combination, e.g. <KeyCombo keys={["Ctrl", "K"]} />. Announced as "Ctrl+K". */
export function KeyCombo({ keys, className }: { keys: readonly string[]; className?: string }) {
  return (
    <span className={cn("inline-flex items-center gap-1", className)} aria-label={keys.join("+")}>
      {keys.map((key) => (
        <Kbd key={key} aria-hidden>
          {key}
        </Kbd>
      ))}
    </span>
  );
}
