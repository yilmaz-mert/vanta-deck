/**
 * Modal dialog (Radix): focus trap, Esc/overlay close, labelled by its title.
 * Content scrolls inside `DialogBody`; header and footer stay put.
 * `resizes`: a dialog whose content grows or shrinks while it is open (a
 * switch that opens options) changes its size smoothly: framer's layout
 * animation (a transform), with its three parts kept unstretched.
 */
import * as DialogPrimitive from "@radix-ui/react-dialog";
import { X } from "lucide-react";
import { motion, type Transition } from "framer-motion";
import { type ComponentProps, createContext, type ReactNode, useContext } from "react";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";
import { DUR, EASE_OUT } from "@/lib/motion";

export const Dialog = DialogPrimitive.Root;

/** As fast as a switch: the size follows its knob. */
const RESIZE: Transition = { duration: DUR.base, ease: EASE_OUT };
/** Framer corrects the radius only from `style`: as `rounded-[16px]`. */
const RADIUS = { borderRadius: 16 };
/** Inside a `resizes` dialog: its parts keep their size while the box glides. */
const Resizing = createContext(false);

const SIZES = {
  sm: "w-[min(440px,calc(100vw-48px))]",
  md: "w-[min(600px,calc(100vw-48px))]",
  lg: "w-[min(860px,calc(100vw-48px))]",
  xl: "w-[min(1100px,calc(100vw-48px))]",
} as const;

/** For `onInteractOutside`: the title bar and the notices lie over the page, not outside the window. */
export const staysForNotices: NonNullable<ComponentProps<typeof DialogPrimitive.Content>["onInteractOutside"]> = (e) => {
  const target = e.detail.originalEvent.target;
  if (target instanceof Element && target.closest("[data-beside-dialog]")) e.preventDefault();
};

export function DialogContent({
  art,
  title,
  description,
  size = "md",
  className,
  resizes = false,
  pinned = false,
  children,
}: {
  /** A small picture before the title: which game this is about. */
  art?: ReactNode;
  title: ReactNode;
  description?: ReactNode;
  size?: keyof typeof SIZES;
  className?: string;
  resizes?: boolean;
  /** A click beside it does not close it: the user comes back to it from another window, often with a click. */
  pinned?: boolean;
  children: ReactNode;
}) {
  const t = useT();
  const Box = resizes ? motion.div : "div";
  const Head = resizes ? motion.header : "header";
  const glide = resizes ? { layout: true, transition: RESIZE, style: RADIUS } : {};
  return (
    <DialogPrimitive.Portal>
      <DialogPrimitive.Overlay className="dialog-overlay fixed inset-0 z-50 bg-scrim" />
      <DialogPrimitive.Content
        asChild
        onInteractOutside={pinned ? (e) => e.preventDefault() : staysForNotices}
        {...(description ? {} : { "aria-describedby": undefined })}
      >
        <Box
          {...glide}
          className={cn(
            "dialog-content fixed top-1/2 left-1/2 z-50 flex max-h-[min(720px,calc(100vh-64px))] -translate-x-1/2 -translate-y-1/2 flex-col",
            "rounded-[16px] border border-card-border bg-popover shadow-[inset_0_1px_0_var(--card-rim),var(--shadow-lift)] outline-none",
            SIZES[size],
            className,
          )}
        >
          <Head {...(resizes ? { layout: "position" as const, transition: RESIZE } : {})} className={cn("flex shrink-0 items-start px-6 pt-5 pb-4", art ? "gap-[17px]" : "gap-4")}>
            {art}
            <div className={cn("min-w-0 flex-1", art && "self-center")}>
              <DialogPrimitive.Title className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">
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
          </Head>
          <Resizing.Provider value={resizes}>{children}</Resizing.Provider>
        </Box>
      </DialogPrimitive.Content>
    </DialogPrimitive.Portal>
  );
}

export function DialogBody({ className, children }: { className?: string; children: ReactNode }) {
  const resizes = useContext(Resizing);
  const Box = resizes ? motion.div : "div";
  return (
    <Box {...(resizes ? { layout: "position" as const, transition: RESIZE } : {})} className={cn("min-h-0 flex-1 overflow-y-auto px-6 pb-5", className)}>
      {children}
    </Box>
  );
}

export function DialogFooter({ className, children }: { className?: string; children: ReactNode }) {
  const resizes = useContext(Resizing);
  const Box = resizes ? motion.footer : "footer";
  return (
    <Box {...(resizes ? { layout: "position" as const, transition: RESIZE } : {})} className={cn("flex shrink-0 items-center gap-3 border-t border-hairline px-6 py-4", className)}>
      {children}
    </Box>
  );
}

export const DialogClose = DialogPrimitive.Close;
