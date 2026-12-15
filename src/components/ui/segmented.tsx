import { useId } from "react";
import { cn } from "@/lib/utils";

/** A small radio group drawn as one control; arrow keys move like any radios. */
export function Segmented<T extends string>({
  label,
  options,
  value,
  onChange,
  disabled = false,
}: {
  label: string;
  options: Record<T, string>;
  value: T;
  onChange: (value: T) => void;
  disabled?: boolean;
}) {
  const name = useId();
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex gap-0.5 rounded-lg border border-hairline bg-canvas p-0.5">
      {(Object.keys(options) as T[]).map((key) => (
        <label
          key={key}
          className={cn(
            "rounded-md px-3 py-1.5 text-[13px] whitespace-nowrap transition-colors duration-150",
            disabled ? "cursor-not-allowed opacity-60" : "cursor-pointer",
            "has-focus-visible:ring-2 has-focus-visible:ring-ring",
            value === key ? "bg-brand-strong font-medium text-primary-foreground" : "text-muted-foreground hover:text-foreground",
          )}
        >
          <input type="radio" name={name} className="sr-only" disabled={disabled} checked={value === key} onChange={() => onChange(key)} />
          {options[key]}
        </label>
      ))}
    </div>
  );
}
