import type { ComponentProps, ReactNode } from "react";
import { cn } from "@/lib/utils";

export const fieldControl =
  "h-9 w-full min-w-0 rounded-lg border border-hairline bg-canvas px-3 text-[13px] text-foreground outline-none " +
  "transition-[border-color] duration-150 placeholder:text-faint hover:border-hairline-strong " +
  "focus-visible:border-brand focus-visible:ring-2 focus-visible:ring-ring/40 disabled:cursor-not-allowed disabled:opacity-50";

export function Input({ className, ...props }: ComponentProps<"input">) {
  return <input className={cn(fieldControl, "select-text", className)} {...props} />;
}

/** Several lines, with the look of `Input`. */
export function Textarea({ className, ...props }: ComponentProps<"textarea">) {
  return <textarea className={cn(fieldControl, "h-auto resize-y py-2 leading-relaxed select-text", className)} {...props} />;
}

/** Visible label + control + helper or error text, wired with ids. */
export function Field({
  id,
  label,
  hint,
  error,
  className,
  children,
}: {
  id: string;
  label: string;
  hint?: ReactNode;
  error?: string | null;
  className?: string;
  children: ReactNode;
}) {
  return (
    <div className={cn("flex min-w-0 flex-col gap-1.5", className)}>
      <label htmlFor={id} className="text-[12px] font-medium text-muted-foreground">
        {label}
      </label>
      {children}
      {error ? (
        <p id={`${id}-error`} role="alert" className="text-[12px] text-destructive">
          {error}
        </p>
      ) : hint ? (
        <p id={`${id}-hint`} className="text-[12px] leading-relaxed text-faint">
          {hint}
        </p>
      ) : null}
    </div>
  );
}
