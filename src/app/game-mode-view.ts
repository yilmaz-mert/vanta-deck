/**
 * Game mode's words and states (Step 16.16): the tray panel, the title bar
 * chip and its list, which Settings rows can act, which rules touch the same
 * things. Pure: no Tauri or React import, so `scripts/game-mode.test.mjs`
 * loads it. Rust (`automation::game_mode`) decides; this only shows.
 */
import type { AutomationRule, GameModeOutcome, GameModePart, GameModeSettings, GameModeView, ServiceStatus } from "@/lib/tauri";
import type { Messages } from "../i18n/index.ts";

type Words = Messages["gameMode"];

/** "12 dk", "1 sa 05 dk" (the library's own duration words). */
export function onFor(view: Pick<GameModeView, "since"> | null, nowSecs: number, time: Messages["library"]["time"]): string {
  const minutes = Math.max(0, Math.floor((nowSecs - (view?.since ?? nowSecs)) / 60));
  const hours = Math.floor(minutes / 60);
  return hours > 0 ? time.hoursMinutes(hours, String(minutes % 60).padStart(2, "0")) : time.minutes(minutes);
}

/** A part that really failed: the amber dot. A missing plan or a stopped service is not one. */
export function hasFailure(view: GameModeView | null): boolean {
  return view?.on === true && view.parts.some((p) => p.outcome === "failed");
}

/** What the other services say, as far as this window knows them (`null` = not read yet). */
export interface Services {
  /** The hardware service and the profile the user chose (`bios` = fans left to the BIOS). */
  hardware: { status: ServiceStatus["state"]; activeProfile: string } | null;
  dpi: ServiceStatus["state"] | null;
}

/** Whether a Settings row can act on this PC, and why not. */
export type FansAvailability = "ok" | "notInstalled" | "stopped" | "bios";
export function fansAvailability(services: Services): FansAvailability {
  const hw = services.hardware;
  if (!hw) return "ok";
  if (hw.status === "notInstalled") return "notInstalled";
  if (hw.status !== "running") return "stopped";
  return hw.activeProfile === "bios" ? "bios" : "ok";
}

/** The DPI choice needs the engine installed (stopped is fine: then nothing happens). */
export function dpiAvailable(services: Services): boolean {
  return services.dpi !== "notInstalled";
}

export type LineTone = "ok" | "idle" | "warn";
export interface PartLine {
  part: GameModePart | "notices";
  tone: LineTone;
  detail: string;
  /** Fainter second half. */
  aside?: string;
}

const TONE: Record<GameModeOutcome, LineTone> = { applied: "ok", shared: "ok", overruled: "idle", skipped: "idle", failed: "warn", untouched: "idle" };

/** The chip's list: what each part did this time, and the notices, which always wait. */
export function partLines(view: GameModeView, services: Services, t: Words): PartLine[] {
  const lines: PartLine[] = view.parts.map(({ part, outcome }) => {
    const line = (detail: string, tone: LineTone = TONE[outcome], aside?: string): PartLine => (aside ? { part, tone, detail, aside } : { part, tone, detail });
    switch (outcome) {
      case "untouched":
        return line(t.done.untouched);
      case "failed":
        return line(t.done.failed);
      case "shared":
        return line(t.done.shared, "ok", t.done.sharedAside);
      case "overruled":
        return line(t.done.overruled);
      case "skipped":
        return line(t.done.powerMissing);
      case "applied":
        break;
    }
    // Fans and the DPI engine were asked: they act only while their service runs.
    switch (part) {
      case "downloads":
        return line(t.done.downloads);
      case "power":
        return line(t.done.power);
      case "fans": {
        const fans = fansAvailability(services);
        if (fans === "notInstalled" || fans === "stopped") return line(t.done.hardwareOff, "idle");
        if (fans === "bios") return line(t.done.fansBios, "idle");
        const profile = view.settings.fanProfile;
        return line(t.done.fans(profile ? t.choices.fans[profile] : ""));
      }
      case "dpi":
        if (services.dpi !== null && services.dpi !== "running") return line(t.done.dpiOff, "idle");
        return line(view.settings.dpi === "stop" ? t.done.dpiStop : t.done.dpiLight);
    }
  });
  lines.push({ part: "notices", tone: "ok", detail: t.done.notices, aside: t.done.noticesAside });
  return lines;
}

/** Enabled rules of the user that change, when a game starts, what game mode is set to change too. */
export function overlaps(settings: GameModeSettings, rules: readonly AutomationRule[] | null): Array<{ part: GameModePart; rules: string[] }> {
  const touched: Record<GameModePart, boolean> = {
    downloads: settings.pauseDownloads,
    power: settings.highPerformance,
    fans: settings.fanProfile !== null,
    dpi: settings.dpi !== "leave",
  };
  const partOf = (rule: AutomationRule): GameModePart | null => {
    switch (rule.action.kind) {
      case "pauseDownloads":
      case "limitDownloads":
        return "downloads";
      case "powerPlan":
        return "power";
      case "fanProfile":
        return "fans";
      case "networkDpiProfile":
        return "dpi";
      default:
        return null;
    }
  };
  const found = new Map<GameModePart, string[]>();
  for (const rule of rules ?? []) {
    const part = partOf(rule);
    if (!rule.enabled || rule.trigger !== "gameLaunched" || part === null || !touched[part]) continue;
    found.set(part, [...(found.get(part) ?? []), rule.name]);
  }
  const order: GameModePart[] = ["downloads", "power", "fans", "dpi"];
  return order.flatMap((part) => {
    const names = found.get(part);
    return names ? [{ part, rules: names }] : [];
  });
}

/** Background notices wait while a game runs or game mode is on (16.15). */
export function shouldHold(runningGames: number, gameModeOn: boolean): boolean {
  return runningGames > 0 || gameModeOn;
}
