import { useId } from "react";
import { nested, RADIUS } from "@/lib/radius";
import { cn } from "@/lib/utils";
import { SlidePill } from "./slide-pill";

/** Its border (1) and padding (2) lie between its own corner and the pill's. */
const PILL_RADIUS = nested(RADIUS.lg, 3);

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
    <div role="radiogroup" aria-label={label} className="isolate inline-flex gap-0.5 rounded-lg border border-hairline bg-canvas p-0.5">
      {(Object.keys(options) as T[]).map((key) => (
        <label
          key={key}
          data-text={options[key]}
          className={cn(
            "relative rounded-[9px] px-3 py-1.5 text-center text-[13px] whitespace-nowrap transition-colors duration-150",
            // As wide as when picked, which is bolder: nothing moves when the choice does.
            "after:invisible after:block after:h-0 after:overflow-hidden after:font-medium after:content-[attr(data-text)]",
            disabled ? "cursor-not-allowed opacity-60" : "cursor-pointer",
            "has-focus-visible:ring-2 has-focus-visible:ring-ring",
            value === key ? "font-medium text-primary-foreground" : "text-muted-foreground hover:text-foreground",
          )}
        >
          <input type="radio" name={name} className="sr-only" disabled={disabled} checked={value === key} onChange={() => onChange(key)} />
          {value === key ? <SlidePill group={name} value={value} radius={PILL_RADIUS} className="bg-brand-strong" /> : null}
          <span className="relative z-10">{options[key]}</span>
        </label>
      ))}
    </div>
  );
}
