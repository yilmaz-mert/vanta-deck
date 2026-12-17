/**
 * Menu (Radix): a short list of actions behind one button. Same panel look as
 * `Select`; arrows, type-ahead and Esc come from Radix.
 */
import * as MenuPrimitive from "@radix-ui/react-dropdown-menu";
import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/** `trigger` is a `Button`; it opens the menu. */
export function Menu({ trigger, children }: { trigger: ReactNode; children: ReactNode }) {
  return (
    // Not modal: a click beside it does what it says instead of only closing the menu.
    <MenuPrimitive.Root modal={false}>
      <MenuPrimitive.Trigger asChild>{trigger}</MenuPrimitive.Trigger>
      <MenuPrimitive.Portal>
        <MenuPrimitive.Content
          align="end"
          sideOffset={6}
          collisionPadding={12}
          className="z-[70] min-w-[220px] max-w-[min(360px,calc(100vw-24px))] rounded-xl border border-hairline-strong bg-surface p-1 text-foreground shadow-2xl shadow-shade outline-none"
        >
          {children}
        </MenuPrimitive.Content>
      </MenuPrimitive.Portal>
    </MenuPrimitive.Root>
  );
}

export function MenuItem({ icon: Icon, disabled = false, hint, onSelect, children }: { icon: LucideIcon; disabled?: boolean; /** On hover. */ hint?: string; onSelect: () => void; children: ReactNode }) {
  return (
    <MenuPrimitive.Item
      disabled={disabled}
      title={hint}
      onSelect={onSelect}
      className={cn(
        "flex cursor-pointer items-center gap-2.5 rounded-[11px] px-3 py-2 text-[13px] outline-none select-none",
        "data-[highlighted]:bg-elevated data-[disabled]:cursor-not-allowed data-[disabled]:opacity-45",
      )}
    >
      <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden />
      {children}
    </MenuPrimitive.Item>
  );
}

export const MenuSeparator = () => <MenuPrimitive.Separator className="my-1 h-px bg-hairline" />;
