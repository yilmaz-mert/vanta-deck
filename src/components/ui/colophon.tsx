import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/**
 * Facts set like a book's colophon: a quiet label in a column of one width,
 * its value beside it, so every value of the page starts on the same line.
 * A hairline stands between two groups, never between two facts.
 */
export function ColophonGroup({ className, children }: { className?: string; children: ReactNode }) {
  return <dl className={cn("flex flex-col border-t border-hairline px-5 py-3 first-of-type:border-t-0 first-of-type:pt-1", className)}>{children}</dl>;
}

/** One fact. Every line is 24 px high and 8 px apart from the next; a value of several lines keeps that rhythm. */
export function ColophonLine({ term, children }: { term: string; children: ReactNode }) {
  return (
    <div className="grid grid-cols-[152px_minmax(0,1fr)] gap-x-6 py-1 leading-6 @max-3xl:grid-cols-[124px_minmax(0,1fr)] @max-3xl:gap-x-4">
      <dt className="text-[12px] leading-6 text-faint">{term}</dt>
      <dd className="min-w-0 text-[13px] leading-6 text-foreground">{children}</dd>
    </div>
  );
}
