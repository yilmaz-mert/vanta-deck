import { Bell, Download, Fan, type LucideIcon, Radar, Zap } from "lucide-react";
import { useEffect, useState } from "react";
import { onFor } from "@/app/game-mode-view";
import { Figure } from "@/components/ui/figure";
import { useT } from "@/i18n";
import type { GameModePart } from "@/lib/tauri";
import { everyWhileVisible } from "@/lib/visible-interval";

export const PART_ICON: Record<GameModePart | "notices", LucideIcon> = { downloads: Download, power: Zap, fans: Fan, dpi: Radar, notices: Bell };

/** How long game mode has been on ("12 dk"). Ticks on its own, so only this text re-renders. */
export function OnFor({ since }: { since: number | null }) {
  const time = useT().library.time;
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => everyWhileVisible(() => setNow(Date.now()), 15_000), []);
  return <Figure>{onFor({ since }, now / 1000, time)}</Figure>;
}
