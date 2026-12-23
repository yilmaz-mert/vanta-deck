import { ImageDown } from "lucide-react";
import { fetchMissingArtwork, hasMissingArtwork, useLibrary } from "@/app/library";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { useT } from "@/i18n";

/** "Fetch missing artwork", with progress while it runs. Works without a key too (Steam, Xbox). */
export function FetchArtworkButton() {
  const t = useT().library.fetchArtwork;
  const missing = useLibrary((s) => s.games.some(hasMissingArtwork));
  const progress = useLibrary((s) => s.artwork);

  return (
    <Button onClick={() => void fetchMissingArtwork()} disabled={progress !== null || !missing}>
      {progress ? <VantaLoader tone="mono" /> : <ImageDown />}
      {progress ? (
        <span aria-live="polite">
          {t.progress}{" "}
          <span className="tabular-nums">
            {Math.min(progress.done + 1, progress.total)}/{progress.total}
          </span>
        </span>
      ) : (
        t.fetchMissing
      )}
    </Button>
  );
}
