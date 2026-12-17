import { Check, Copy } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useT } from "@/i18n";
import { Button } from "./button";

/** Copies a text that is put together when pressed. `text` may reject: `onFail` says so. */
export function CopyButton({ label, hint, text, onFail }: { label: string; hint?: string; text: () => Promise<string>; onFail: (error: unknown) => void }) {
  const t = useT().common;
  const [copied, setCopied] = useState(false);
  const timer = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(await text());
      setCopied(true);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setCopied(false), 1500);
    } catch (e) {
      onFail(e);
    }
  };
  return (
    <Button size="sm" variant="ghost" title={hint} onClick={() => void copy()}>
      {copied ? <Check className="text-foreground" aria-hidden /> : <Copy aria-hidden />}
      {/* As wide as the longer of the two: nothing beside it moves. */}
      <span className="grid" aria-live="polite">
        <span aria-hidden={copied} className={copied ? "invisible col-start-1 row-start-1" : "col-start-1 row-start-1"}>
          {label}
        </span>
        {copied ? <span className="col-start-1 row-start-1 text-left">{t.copied}</span> : null}
      </span>
    </Button>
  );
}
