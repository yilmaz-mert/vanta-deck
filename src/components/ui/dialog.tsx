/**
 * Modal dialog (Radix): focus trap, Esc/overlay close, labelled by its title.
 * Content scrolls inside `DialogBody`; header and footer stay put.
 */
import * as DialogPrimitive from "@radix-ui/react-dialog";
import { X } from "lucide-react";
import type { ReactNode } from "react";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";

export const Dialog = DialogPrimitive.Root;

const SIZES = {
  sm: "w-[min(440px,calc(100vw-48px))]",
  md: "w-[min(600px,calc(100vw-48px))]",
  lg: "w-[min(860px,calc(100vw-48px))]",
  xl: "w-[min(1100px,calc(100vw-48px))]",
} as const;

export function DialogContent({
  title,
  description,
  size = "md",
  className,
  children,
}: {
  title: string;
  description?: ReactNode;
  size?: keyof typeof SIZES;
  className?: string;
  children: ReactNode;
}) {
  const t = useT();
  return (
    <DialogPrimitive.Portal>
      <DialogPrimitive.Overlay className="dialog-overlay fixed inset-0 z-50 bg-scrim" />
      <DialogPrimitive.Content
        className={cn(
          "dialog-content fixed top-1/2 left-1/2 z-50 flex max-h-[min(720px,calc(100vh-64px))] -translate-x-1/2 -translate-y-1/2 flex-col",
          "rounded-[16px] border border-card-border bg-surface shadow-[inset_0_1px_0_var(--card-rim),0_24px_60px_-24px_rgb(0_0_0/0.6)] outline-none",
          SIZES[size],
          className,
        )}
        {...(description ? {} : { "aria-describedby": undefined })}
      >
        <header className="flex shrink-0 items-start gap-4 px-6 pt-5 pb-4">
          <div className="min-w-0 flex-1">
            <DialogPrimitive.Title className="text-[16px] font-semibold tracking-[-0.01em] text-foreground">
              {title}
            </DialogPrimitive.Title>
            {description ? (
              <DialogPrimitive.Description className="mt-1 text-[13px] leading-relaxed text-muted-foreground">
                {description}
              </DialogPrimitive.Description>
            ) : null}
          </div>
          <DialogPrimitive.Close
            aria-label={t.common.close}
            className="-mt-1 -mr-2 grid size-8 shrink-0 place-items-center rounded-lg text-muted-foreground outline-none hover:bg-elevated hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
          >
            <X className="size-4" aria-hidden />
          </DialogPrimitive.Close>
        </header>
        {children}
      </DialogPrimitive.Content>
    </DialogPrimitive.Portal>
  );
}

export function DialogBody({ className, children }: { className?: string; children: ReactNode }) {
  return <div className={cn("min-h-0 flex-1 overflow-y-auto px-6 pb-5", className)}>{children}</div>;
}

export function DialogFooter({ className, children }: { className?: string; children: ReactNode }) {
  return (
    <footer className={cn("flex shrink-0 items-center gap-3 border-t border-hairline px-6 py-4", className)}>
      {children}
    </footer>
  );
}

export const DialogClose = DialogPrimitive.Close;
