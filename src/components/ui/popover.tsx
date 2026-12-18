/**
 * Popover (Radix): a small panel tied to the control that opened it. Not
 * modal: Esc, a click beside it and the trigger close it; focus moves in and
 * back to the trigger. Inside a Radix dialog it is the upper layer: Esc and a
 * click beside it close only the popover, a click in it leaves the dialog be.
 * Placed by Radix: flips and slides to stay inside the window, follows its
 * anchor when the list under it scrolls.
 */
import * as PopoverPrimitive from "@radix-ui/react-popover";
import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

export const Popover = PopoverPrimitive.Root;
export const PopoverTrigger = PopoverPrimitive.Trigger;
/** Places the panel beside something other than the trigger (a whole field, not its swatch). */
export const PopoverAnchor = PopoverPrimitive.Anchor;
/** Names the panel for screen readers (`aria-labelledby`); may be visible or `sr-only`. */
export const PopoverTitle = PopoverPrimitive.Title;

export function PopoverContent({
  className,
  align = "start",
  sideOffset = 8,
  collisionPadding = 12,
  ...props
}: ComponentProps<typeof PopoverPrimitive.Content>) {
  return (
    <PopoverPrimitive.Portal>
      <PopoverPrimitive.Content
        align={align}
        sideOffset={sideOffset}
        collisionPadding={collisionPadding}
        className={cn(
          "popover-content z-[70] max-w-[calc(100vw-24px)] rounded-[14px] border border-hairline-strong bg-popover text-popover-foreground shadow-2xl shadow-shade outline-none",
          className,
        )}
        {...props}
      />
    </PopoverPrimitive.Portal>
  );
}
