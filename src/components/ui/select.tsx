/**
 * Select (Radix): the app's one dropdown, so no screen opens the native grey
 * Windows list. Same field look as `Input`, same panel look as `Dialog`;
 * arrows/Home/End/type-ahead/Esc come from Radix.
 */
import * as SelectPrimitive from "@radix-ui/react-select";
import { Check, ChevronDown } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "@/lib/utils";
import { fieldControl } from "./input";

export interface SelectOption {
  value: string;
  label: ReactNode;
  disabled?: boolean;
}

/** Radix refuses an item whose value is `""`; the "none" choice travels as this. */
const EMPTY = "\u0000empty";
const toRadix = (value: string) => (value === "" ? EMPTY : value);
const fromRadix = (value: string) => (value === EMPTY ? "" : value);

export function Select({
  value,
  onValueChange,
  options,
  id,
  className,
  disabled,
  placeholder,
  "aria-label": ariaLabel,
}: {
  value: string;
  onValueChange: (value: string) => void;
  options: readonly SelectOption[];
  id?: string;
  className?: string;
  disabled?: boolean;
  placeholder?: string;
  "aria-label"?: string;
}) {
  // Without a "none" choice, `""` means nothing is picked yet: Radix then shows the placeholder.
  const current = options.some((option) => option.value === "") ? toRadix(value) : value;
  return (
    <SelectPrimitive.Root value={current} onValueChange={(v) => onValueChange(fromRadix(v))} {...(disabled === undefined ? {} : { disabled })}>
      <SelectPrimitive.Trigger
        {...(id === undefined ? {} : { id })}
        {...(ariaLabel === undefined ? {} : { "aria-label": ariaLabel })}
        className={cn(fieldControl, "flex cursor-pointer items-center justify-between gap-2 text-left data-[placeholder]:text-faint", className)}
      >
        <span className="min-w-0 flex-1 truncate">
          <SelectPrimitive.Value {...(placeholder === undefined ? {} : { placeholder })} />
        </span>
        <SelectPrimitive.Icon asChild>
          <ChevronDown className="size-4 shrink-0 text-faint" aria-hidden />
        </SelectPrimitive.Icon>
      </SelectPrimitive.Trigger>
      <SelectPrimitive.Portal>
        <SelectPrimitive.Content
          position="popper"
          sideOffset={6}
          collisionPadding={12}
          className={cn(
            "z-[70] min-w-[var(--radix-select-trigger-width)] max-w-[min(480px,calc(100vw-24px))] overflow-hidden",
            "max-h-[min(320px,var(--radix-select-content-available-height))]",
            "rounded-xl border border-hairline-strong bg-surface text-foreground shadow-2xl shadow-shade",
          )}
        >
          <SelectPrimitive.Viewport className="p-1">
            {options.map((option) => (
              <SelectPrimitive.Item
                key={option.value}
                value={toRadix(option.value)}
                {...(option.disabled === undefined ? {} : { disabled: option.disabled })}
                className={cn(
                  "relative flex cursor-pointer items-center gap-2 rounded-[11px] py-2 pr-8 pl-3 text-[13px] outline-none select-none",
                  "data-[highlighted]:bg-elevated data-[highlighted]:text-foreground data-[state=checked]:font-medium",
                  "data-[disabled]:cursor-not-allowed data-[disabled]:opacity-50",
                )}
              >
                <SelectPrimitive.ItemText>{option.label}</SelectPrimitive.ItemText>
                <SelectPrimitive.ItemIndicator className="absolute right-2.5 grid place-items-center text-brand">
                  <Check className="size-4" aria-hidden />
                </SelectPrimitive.ItemIndicator>
              </SelectPrimitive.Item>
            ))}
          </SelectPrimitive.Viewport>
        </SelectPrimitive.Content>
      </SelectPrimitive.Portal>
    </SelectPrimitive.Root>
  );
}
