import { useEffect } from "react";
import { useUiStore } from "@/app/ui-store";
import { events } from "@/lib/tauri";
import { useSubscription } from "@/lib/use-subscription";

/** `Ctrl+K` inside the window toggles the palette; the global `Alt+Shift+V` (Rust) opens it. */
export function usePaletteHotkeys(): void {
  const togglePalette = useUiStore((s) => s.togglePalette);
  const setPaletteOpen = useUiStore((s) => s.setPaletteOpen);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        togglePalette();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [togglePalette]);

  useSubscription(events.onOpenCommandPalette, () => setPaletteOpen(true));
}
