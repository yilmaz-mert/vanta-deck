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
  /** Options that follow one another under the same heading. */
  group?: string;
}

/** Radix refuses an item whose value is `""`; the "none" choice travels as this. */
const EMPTY = "\u0000empty";
const toRadix = (value: string) => (value === "" ? EMPTY : value);
const fromRadix = (value: string) => (value === EMPTY ? "" : value);

/** Runs of options with the same heading. */
function groupsOf(options: readonly SelectOption[]): { heading: string | undefined; options: SelectOption[] }[] {
  const groups: { heading: string | undefined; options: SelectOption[] }[] = [];
  for (const option of options) {
    const last = groups.at(-1);
    if (last && last.heading === option.group) last.options.push(option);
    else groups.push({ heading: option.group, options: [option] });
  }
  return groups;
}

export function Select({
  value,
  onValueChange,
  options,
  id,
  className,
  disabled,
  placeholder,
  narrows = false,
  "aria-label": ariaLabel,
}: {
  value: string;
  onValueChange: (value: string) => void;
  options: readonly SelectOption[];
  id?: string;
  className?: string;
  disabled?: boolean;
  placeholder?: string;
  /** The choice hides part of what the page lists: it wears the colour of a choice, or the rest would seem gone. */
  narrows?: boolean;
  "aria-label"?: string;
}) {
  // Without a "none" choice, `""` means nothing is picked yet: Radix then shows the placeholder.
  const current = options.some((option) => option.value === "") ? toRadix(value) : value;
  return (
    <SelectPrimitive.Root value={current} onValueChange={(v) => onValueChange(fromRadix(v))} {...(disabled === undefined ? {} : { disabled })}>
      <SelectPrimitive.Trigger
        {...(id === undefined ? {} : { id })}
        {...(ariaLabel === undefined ? {} : { "aria-label": ariaLabel })}
        className={cn(fieldControl, "flex cursor-pointer items-center justify-between gap-2 text-left data-[placeholder]:text-faint", narrows && "border-brand bg-brand/12 hover:border-brand", className)}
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
            "rounded-xl border border-hairline-strong bg-popover text-foreground shadow-float",
          )}
        >
          <SelectPrimitive.Viewport className="p-1">
            {groupsOf(options).map(({ heading, options: list }, i) => {
              const items = list.map((option) => (
              <SelectPrimitive.Item
                key={option.value}
                value={toRadix(option.value)}
                {...(option.disabled === undefined ? {} : { disabled: option.disabled })}
                className={cn(
                  "relative flex cursor-pointer items-center gap-2 rounded-[7px] py-2 pr-8 pl-3 text-[13px] outline-none select-none",
                  "data-[highlighted]:bg-row-selected data-[highlighted]:text-foreground data-[state=checked]:font-medium",
                  "data-[disabled]:cursor-not-allowed data-[disabled]:opacity-50",
                )}
              >
                <SelectPrimitive.ItemText>{option.label}</SelectPrimitive.ItemText>
                <SelectPrimitive.ItemIndicator className="absolute right-2.5 grid place-items-center text-brand">
                  <Check className="size-4" aria-hidden />
                </SelectPrimitive.ItemIndicator>
              </SelectPrimitive.Item>
              ));
              return heading === undefined ? (
                items
              ) : (
                <SelectPrimitive.Group key={heading}>
                  <SelectPrimitive.Label className={cn("px-3 pb-1 text-[11px] text-faint", i === 0 ? "pt-1" : "pt-2.5")}>{heading}</SelectPrimitive.Label>
                  {items}
                </SelectPrimitive.Group>
              );
            })}
          </SelectPrimitive.Viewport>
        </SelectPrimitive.Content>
      </SelectPrimitive.Portal>
    </SelectPrimitive.Root>
  );
}
