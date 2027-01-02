import { useState } from "react";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";

/** What a title is about, under its name: three lines, and the rest when asked for. */
export function Summary({ text }: { text: string }) {
  const p = useT().media.page;
  const [all, setAll] = useState(false);
  const long = text.length > 280;
  return (
    <div className="mt-5 max-w-[74ch]">
      <p className={cn("text-[13px] leading-relaxed text-pretty text-muted-foreground select-text", long && !all && "line-clamp-3")}>{text}</p>
      {long ? (
        <button type="button" aria-expanded={all} onClick={() => setAll(!all)} className="mt-1 rounded text-[12px] font-medium text-foreground outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring">
          {all ? p.less : p.more}
        </button>
      ) : null}
    </div>
  );
}
