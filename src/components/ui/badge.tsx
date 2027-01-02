import { cva, type VariantProps } from "class-variance-authority";
import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

/** The look alone, for an element that cannot be a `<span>`. A fill with a visible edge is a button's (`button.tsx`): a badge has one or the other, but for the three that carry a state's colour. */
export const badgeVariants = cva(
  "inline-flex shrink-0 items-center whitespace-nowrap rounded-md border font-medium [&_svg]:shrink-0",
  {
    variants: {
      tone: {
        /** A fact. */
        neutral: "border-hairline text-muted-foreground",
        /** The fact that matters here, or something finished (with a tick). */
        strong: "border-transparent bg-elevated text-foreground",
        /** Coming in right now. */
        download: "border-transparent bg-work-download/12 text-foreground",
        /** Being installed right now. */
        install: "border-transparent bg-work-install/12 text-foreground",
        /** In force right now. */
        live: "border-brand/35 bg-brand/10 text-foreground",
        warning: "border-warning/40 bg-warning/10 text-warning",
        error: "border-destructive/40 bg-destructive/10 text-destructive",
      },
      size: {
        sm: "h-5 gap-1 px-1.5 text-[11px] [&_svg]:size-3",
        md: "h-6 gap-1.5 px-2 text-[12px] [&_svg]:size-3.5",
      },
    },
    defaultVariants: { tone: "neutral", size: "md" },
  },
);

export type BadgeProps = ComponentProps<"span"> & VariantProps<typeof badgeVariants>;

export function Badge({ className, tone, size, ...props }: BadgeProps) {
  return <span className={cn(badgeVariants({ tone, size }), className)} {...props} />;
}
