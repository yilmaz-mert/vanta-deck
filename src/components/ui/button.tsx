import { cva, type VariantProps } from "class-variance-authority";
import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

const buttonVariants = cva(
  [
    "inline-flex shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-lg font-medium",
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
        primary:
          "bg-brand-strong text-primary-foreground hover:bg-brand-strong-hover disabled:hover:bg-brand-strong [--ink-text-dot:currentColor] [--ink-text:currentColor]",
        secondary:
          "border border-hairline bg-elevated text-foreground hover:border-hairline-strong hover:bg-elevated-hover disabled:hover:bg-elevated",
        danger:
          "border border-destructive/40 bg-elevated text-destructive hover:border-destructive/60 hover:bg-elevated-hover disabled:hover:bg-elevated [--ink-text-dot:currentColor] [--ink-text:currentColor]",
        ghost: "text-muted-foreground hover:bg-elevated hover:text-foreground disabled:hover:bg-transparent",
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
