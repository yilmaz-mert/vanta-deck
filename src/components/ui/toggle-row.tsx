import { useId } from "react";
import { Switch } from "./switch";

/** A switch with its name and one line about what it does. `pending`: its value is not known yet. */
export function ToggleRow({
  title,
  hint,
  checked,
  pending = false,
  disabled,
  onChange,
}: {
  title: string;
  hint: string;
  checked: boolean;
  pending?: boolean;
  disabled: boolean;
  onChange: (on: boolean) => void;
}) {
  const id = useId();
  return (
    <div className="flex items-start gap-4">
      <div className="min-w-0 flex-1">
        <p id={id} className="text-[13px] font-medium text-foreground">
          {title}
        </p>
        <p id={`${id}-hint`} className="mt-0.5 max-w-[76ch] text-[12px] leading-relaxed text-muted-foreground">
          {hint}
        </p>
      </div>
      <Switch className="mt-0.5" aria-labelledby={id} aria-describedby={`${id}-hint`} checked={checked} pending={pending} disabled={disabled} onCheckedChange={onChange} />
    </div>
  );
}
