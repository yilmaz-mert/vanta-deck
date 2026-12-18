import { ArrowDownToLine, RotateCw, TriangleAlert } from "lucide-react";
import { useEffect } from "react";
import { ProgressBar } from "@/components/ui/progress-bar";
import { useT } from "@/i18n";
import { formatPercent } from "@/lib/format";
import { cn } from "@/lib/utils";
import { installUpdate, startUpdates, useUpdate } from "./store";
import { updateChip } from "./update-view";

/**
 * The title bar's one word about updates, left of the window buttons. Nothing
 * while up to date, asking or offline; only the download has a colour.
 */
export function UpdateChip() {
  // The status, not the chip: a selector must not build a new object each time.
  const chip = updateChip(useUpdate((s) => s.status));
  const t = useT().shell.update;

  useEffect(startUpdates, []);

  if (chip.kind === "none") return null;

  const waiting =
    chip.kind === "ready" ? chip.waiting.map((item) => `${t.kinds[item.kind]}: ${item.title}`).join(", ") : "";
  const { label, hint } = {
    available: { label: t.available, hint: t.availableHint(chip.version) },
    downloading: { label: t.downloading, hint: t.downloadingHint(chip.version) },
    ready: { label: t.ready, hint: t.readyHint(chip.version, waiting) },
    installing: { label: t.installing, hint: t.installingHint(chip.version) },
    failed: { label: t.failed, hint: chip.kind === "failed" && chip.signature ? t.signatureHint : t.failedHint },
  }[chip.kind];
  const running = chip.kind === "downloading" || chip.kind === "installing";

  return (
    <button
      type="button"
      title={hint}
      aria-label={`${label}. ${hint}`}
      disabled={running}
      onClick={() => void installUpdate()}
      className={cn(
        "relative mr-2 flex h-7 shrink-0 items-center gap-1.5 overflow-hidden whitespace-nowrap rounded-md border px-2.5 text-[12px] font-medium transition-colors duration-150",
        "outline-none focus-visible:ring-2 focus-visible:ring-ring",
        chip.kind === "failed"
          ? "border-hairline text-warning hover:bg-elevated"
          : "border-hairline text-muted-foreground hover:border-hairline-strong hover:bg-elevated hover:text-foreground",
        running && "cursor-default hover:bg-transparent",
      )}
    >
      {chip.kind === "failed" ? (
        <TriangleAlert className="size-3.5" aria-hidden />
      ) : chip.kind === "ready" || chip.kind === "installing" ? (
        <RotateCw className="size-3.5" aria-hidden />
      ) : (
        <ArrowDownToLine className="size-3.5" aria-hidden />
      )}
      <span>{label}</span>
      {chip.kind === "downloading" ? (
        <>
          <span className="numeric text-work-download">{chip.share === null ? "…" : formatPercent(chip.share)}</span>
          <ProgressBar
            value={chip.share}
            work="download"
            size="sm"
            label={hint}
            className="absolute inset-x-0 bottom-0 rounded-none"
          />
        </>
      ) : null}
    </button>
  );
}
