import { cva, type VariantProps } from "class-variance-authority";
import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

const buttonVariants = cva(
  [
    // Every kind has the edge, so that all are as wide and a change of kind moves nothing.
    "inline-flex shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-lg border border-transparent font-medium",
    "transition-[background-color,border-color,color,scale] duration-150 ease-out",
    // Press: a small sink, `scale` only (a transform: no layout); none when disabled or with reduced motion.
    "enabled:motion-safe:active:scale-[0.97]",
    "outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-canvas",
    "disabled:cursor-not-allowed disabled:opacity-45",
    "[&_svg]:pointer-events-none [&_svg]:size-4 [&_svg]:shrink-0",
  ],
  {
    variants: {
      variant: {
        /** What this screen is for: one at a time. */
        primary:
          "border-brand-control bg-brand-strong text-primary-foreground hover:bg-brand-strong-hover disabled:hover:bg-brand-strong [--ink-text-dot:currentColor] [--ink-text:currentColor]",
        /** A real action beside it. */
        secondary:
          "border-button-edge bg-button text-foreground hover:bg-button-hover disabled:hover:bg-button",
        /** Deletes now: the last button of a question. */
        danger:
          "border-destructive/80 bg-transparent text-destructive hover:border-destructive hover:bg-danger-hover disabled:hover:border-destructive/80 disabled:hover:bg-transparent [--ink-text-dot:currentColor] [--ink-text:currentColor]",
        /** Tools, and the way out of a question. */
        ghost: "text-muted-foreground hover:bg-control-hover hover:text-foreground disabled:hover:bg-transparent disabled:hover:text-muted-foreground",
        /** Opens the question whether to delete: calm until it is pointed at. */
        quietDanger:
          "text-muted-foreground hover:bg-danger-hover hover:text-destructive focus-visible:text-destructive disabled:hover:bg-transparent disabled:hover:text-muted-foreground",
      },
      size: {
        sm: "h-8 px-3 text-[13px]",
        md: "h-9 px-3.5 text-[13px]",
        icon: "size-8",
      },
    },
    defaultVariants: { variant: "secondary", size: "md" },
  },
);

export type ButtonProps = ComponentProps<"button"> & VariantProps<typeof buttonVariants>;

export function Button({ className, variant, size, type = "button", ...props }: ButtonProps) {
  return <button type={type} className={cn(buttonVariants({ variant, size }), className)} {...props} />;
}
