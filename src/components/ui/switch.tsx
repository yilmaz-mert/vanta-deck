import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

type SwitchProps = Omit<ComponentProps<"button">, "onChange" | "role"> & {
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
  /**
   * The value is not known yet: an empty place of the same size. The switch
   * is drawn once it is known, already where it belongs; one kept hidden
   * meanwhile still slid from off to on as it appeared (its knob's transition).
   */
  pending?: boolean;
};

export function Switch({ checked, onCheckedChange, pending = false, className, ...props }: SwitchProps) {
  if (pending) return <span aria-hidden className={cn("inline-block h-5 w-9 shrink-0", className)} />;
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      data-state={checked ? "checked" : "unchecked"}
      onClick={() => onCheckedChange(!checked)}
      className={cn(
        "relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border border-control-edge bg-elevated",
        "transition-colors duration-150 data-[state=checked]:border-brand-control data-[state=checked]:bg-brand-strong",
        "outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-surface",
        className,
      )}
      {...props}
    >
      <span
        aria-hidden
        className={cn(
          "block size-3.5 rounded-full shadow-sm transition-transform duration-150 ease-out",
          checked ? "translate-x-[18px] bg-primary-foreground" : "translate-x-[2px] bg-switch-off",
        )}
      />
    </button>
  );
}
