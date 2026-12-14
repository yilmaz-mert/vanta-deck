import { ImageDown } from "lucide-react";
import { fetchMissingArtwork, hasMissingArtwork, useLibrary } from "@/app/library";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";

/** "Fetch missing artwork", with progress while it runs. Hidden without a key. */
export function FetchArtworkButton() {
  const configured = useLibrary((s) => s.sgdbConfigured);
  const missing = useLibrary((s) => s.games.some(hasMissingArtwork));
  const progress = useLibrary((s) => s.artwork);
  if (!configured) return null;

  return (
    <Button onClick={() => void fetchMissingArtwork()} disabled={progress !== null || !missing}>
      {progress ? <VantaLoader tone="mono" /> : <ImageDown />}
      {progress ? (
        <span aria-live="polite">
          Görseller{" "}
          <span className="numeric">
            {Math.min(progress.done + 1, progress.total)}/{progress.total}
          </span>
        </span>
      ) : (
        "Eksik görselleri çek"
      )}
    </Button>
  );
}
