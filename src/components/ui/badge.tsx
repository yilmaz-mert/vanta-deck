import { cva, type VariantProps } from "class-variance-authority";
import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

const badgeVariants = cva(
  "inline-flex h-6 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-md px-2 text-[12px] font-medium [&_svg]:size-3.5 [&_svg]:shrink-0",
  {
    variants: {
      tone: {
        /** Shipped / working. */
        done: "border border-brand-alt/25 bg-brand-alt/[0.07] text-foreground [&_svg]:text-brand-alt",
        /** Up next. */
        next: "border border-hairline bg-elevated text-foreground",
        /** On the roadmap, not started. */
        planned: "border border-dashed border-hairline-strong text-faint",
        neutral: "border border-hairline text-muted-foreground",
      },
    },
    defaultVariants: { tone: "neutral" },
  },
);

export type BadgeProps = ComponentProps<"span"> & VariantProps<typeof badgeVariants>;

export function Badge({ className, tone, ...props }: BadgeProps) {
  return <span className={cn(badgeVariants({ tone }), className)} {...props} />;
}
