import { cn } from "@/lib/utils";

/**
 * A measured number: the digits in the face of the place it stands in (`numeric`), what they
 * count in the interface font. `unit`: its size where the number is 15 px or larger (28 → 15,
 * 20 → 12, 15 → 11); it is then quieter too. The percent sign belongs to the number.
 */
export function Figure({ children, unit }: { children: string; unit?: 15 | 12 | 11 }) {
  return (
    <span className="whitespace-nowrap">
      {children.split(/([%\d]+(?:[.,:]\d+)*%?)/).map((part, i) =>
        i % 2 === 1 || part === "" ? (
          part
        ) : (
          <span
            key={i}
            className={cn(
              "font-sans tracking-normal whitespace-pre",
              unit && "font-medium text-muted-foreground",
              unit === 15 && "text-[15px]",
              unit === 12 && "text-[12px]",
              unit === 11 && "text-[11px]",
            )}
          >
            {/* A narrower space beside a large number. */}
            {unit ? part.replace(/ /g, "\u2005") : part}
          </span>
        ),
      )}
    </span>
  );
}
