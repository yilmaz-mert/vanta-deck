import { type CSSProperties, useEffect, useId, useRef } from "react";
import { Figure } from "@/components/ui/figure";
import { cn } from "@/lib/utils";

/** `hold`: still under the pointer; `key`: one press, perhaps of many; `now`: meant as it is. */
export type Touch = "hold" | "key" | "now";

/** A slider with its value in words. It also says when the hand lets go (`onRelease`). */
export function Range({
  label,
  hint,
  value,
  min,
  max,
  format,
  onChange,
  onRelease,
  large = false,
}: {
  label: string;
  hint?: string;
  value: number;
  min: number;
  max: number;
  format: (value: number) => string;
  onChange: (value: number, touch: Touch) => void;
  onRelease: () => void;
  /** The one value the panel is about. */
  large?: boolean;
}) {
  const id = useId();
  const input = useRef<HTMLInputElement>(null);
  const held = useRef(false);
  const release = useRef(onRelease);
  useEffect(() => {
    release.current = onRelease;
  });
  // The browser's own `change` comes when a drag ends, wherever the pointer is then; React's `onChange` is every step of it.
  useEffect(() => {
    const element = input.current;
    if (element === null) return;
    const done = () => {
      if (held.current) release.current();
      held.current = false;
    };
    element.addEventListener("change", done);
    return () => element.removeEventListener("change", done);
  }, []);
  return (
    <div>
      <div className="flex items-baseline justify-between gap-4">
        <label htmlFor={id} className="text-[12px] text-muted-foreground">
          {label}
        </label>
        <span className={cn("numeric text-foreground", large ? "text-[28px] leading-none font-semibold tracking-[-0.02em]" : "text-[13px]")}>{large ? <Figure unit={15}>{format(value)}</Figure> : <Figure>{format(value)}</Figure>}</span>
      </div>
      <input
        ref={input}
        id={id}
        type="range"
        min={min}
        max={max}
        value={value}
        aria-valuetext={format(value)}
        {...(hint === undefined ? {} : { "aria-describedby": `${id}-hint` })}
        onPointerDown={() => (held.current = true)}
        onChange={(event) => onChange(Number(event.target.value), held.current ? "hold" : "key")}
        onBlur={onRelease}
        style={{ "--share": (value - min) / (max - min) } as CSSProperties}
        className={cn("slider block w-full cursor-pointer rounded-full outline-none focus-visible:ring-2 focus-visible:ring-ring", large ? "mt-4" : "mt-1.5")}
      />
      {hint === undefined ? null : (
        <p id={`${id}-hint`} className={cn("text-[12px] leading-relaxed text-faint", large ? "mt-2.5" : "mt-1.5")}>
          {hint}
        </p>
      )}
    </div>
  );
}
