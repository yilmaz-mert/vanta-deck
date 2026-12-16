/** A fan's line and the sentence at the top in words. */
import type { Messages } from "@/i18n";
import { formatTemp, formatWholePercent } from "@/lib/format";
import type { FanLine } from "./hardware-view";

/** `warn`: something is wrong with the fan. */
export function lineText({ hardware: t }: Messages, { kind, source, temp, duty, phase }: FanLine): { text: string; warn: boolean } {
  const lines = t.fans.lines;
  const to = duty === null ? "—" : formatWholePercent(duty);
  switch (kind) {
    case "curve": {
      const sensor = [source === null ? null : t.fan.sources[source], temp === null ? null : formatTemp(temp)].filter((part) => part !== null).join(" ") || lines.onCurve;
      return { text: duty === 0 ? lines.curveStops(sensor) : lines.curve(sensor, to), warn: false };
    }
    case "fixed":
    case "hand":
    case "boost":
      return { text: lines[kind](to), warn: false };
    case "calibrating":
      return { text: phase === null ? lines.unknown : t.calibration.phases[phase], warn: false };
    case "critical":
    case "lostSensor":
    case "stalled":
      return { text: lines[kind], warn: true };
    case "stopped":
    case "board":
    case "identify":
    case "queued":
    case "readOnly":
    case "empty":
    case "unknown":
      return { text: lines[kind], warn: false };
  }
}

/** Ready-made profiles have a name in the interface's language. */
export function profileName({ hardware: t }: Messages, profile: { id: string; name: string } | null, id = profile?.id ?? ""): string {
  const names: Partial<Record<string, string>> = t.profiles;
  return names[id] ?? profile?.name ?? id;
}
