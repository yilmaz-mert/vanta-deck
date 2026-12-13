import { useId } from "react";
import { cn } from "@/lib/utils";

/** A small radio group drawn as one control; arrow keys move like any radios. */
export function Segmented<T extends string>({
  label,
  options,
  value,
  onChange,
}: {
  label: string;
  options: Record<T, string>;
  value: T;
  onChange: (value: T) => void;
}) {
  const name = useId();
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex gap-0.5 rounded-lg border border-hairline bg-canvas p-0.5">
      {(Object.keys(options) as T[]).map((key) => (
        <label
          key={key}
          className={cn(
            "cursor-pointer rounded-md px-3 py-1.5 text-[13px] transition-colors duration-150",
            "has-focus-visible:ring-2 has-focus-visible:ring-ring",
            value === key ? "bg-brand-strong font-medium text-primary-foreground" : "text-muted-foreground hover:text-foreground",
          )}
        >
          <input type="radio" name={name} className="sr-only" checked={value === key} onChange={() => onChange(key)} />
          {options[key]}
        </label>
      ))}
    </div>
  );
}
