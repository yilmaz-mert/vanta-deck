import { Check, Copy, FolderOpen } from "lucide-react";
import { useState } from "react";
import { useT } from "@/i18n";
import { Button } from "./button";

/** A long path on one line (full path in the tooltip) with copy and open. */
export function PathActions({ path, onOpen }: { path: string; onOpen: () => void }) {
  const t = useT();
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(path);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch (e) {
      console.error("copy failed", e);
    }
  };

  return (
    <span className="flex min-w-0 items-center gap-1">
      <span className="numeric min-w-0 flex-1 truncate select-text" title={path}>
        {path}
      </span>
      <Button size="icon" variant="ghost" className="size-7" aria-label={copied ? t.common.copied : t.common.copyPath} title={t.common.copyPath} onClick={() => void copy()}>
        {copied ? <Check className="text-foreground" /> : <Copy />}
      </Button>
      <Button size="icon" variant="ghost" className="size-7" aria-label={t.common.openInExplorer} title={t.common.openInExplorer} onClick={onOpen}>
        <FolderOpen />
      </Button>
    </span>
  );
}
