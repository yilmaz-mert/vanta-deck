/**
 * What the ClawdStage section shows, worked out from the state Rust sends.
 * No Tauri or React import: `scripts/clawdstage-view.test.mjs` runs it.
 */
import type { ClawdstageCardChanges, ClawdstageCardSettings, ClawdstageLive, ClawdstageProject, ClawdstageProjectPage, ClawdstageState } from "../../lib/tauri.ts";

export type ClawdstageStatus = "off" | "installing" | "starting" | "running" | "paused" | "stopping" | "removing" | "failed";

export function statusOf(state: ClawdstageState): { status: ClawdstageStatus; tone: "ok" | "idle" | "error" } {
  if (state.phase !== "running") return { status: state.phase, tone: state.phase === "failed" ? "error" : "idle" };
  return isPaused(state) ? { status: "paused", tone: "idle" } : { status: "running", tone: "ok" };
}

/**
 * The word about a newer version beside the status. `pressed`: here, a moment
 * ago; the state may not say so yet. Switched off meanwhile, nothing comes of it.
 */
export function updateOf(state: ClawdstageState, pressed: boolean): { version: string; doing: "offered" | "running" | "needsApp" } | null {
  if (!state.enabled) return null;
  if (state.updating !== null) return { version: state.updating, doing: "running" };
  if (state.update === null) return null;
  return { version: state.update.version, doing: state.update.needsApp ? "needsApp" : pressed ? "running" : "offered" };
}

/** As ClawdStage itself says; `pausedByUser` and `pausedByGame` are only the reasons. */
export const isPaused = (state: ClawdstageState): boolean => state.live?.paused === true;

/** Why no card is shown in the preview; `null` when there is one. */
export function whyNoCard(state: ClawdstageState): "off" | "noAnswer" | "pausedByGame" | "pausedByUser" | "notConnected" | "noCard" | null {
  if (state.phase !== "running") return "off";
  if (state.live === null) return "noAnswer";
  if (isPaused(state)) return state.pausedByGame ? "pausedByGame" : "pausedByUser";
  if (state.live.card !== null) return null;
  return state.live.hooksAgreed ? "noCard" : "notConnected";
}

/** The hooks, as ClawdStage sees them while it answers; at rest what the user agreed to. */
export function connectionOf(state: ClawdstageState): { said: "connected" | "hooksLeft" | "notThere" | "notAgreed" | "whileOff" | "noAnswer"; connected: boolean } {
  const { live } = state;
  if (live === null) return { said: !state.agreed ? "notAgreed" : state.phase === "running" ? "noAnswer" : "whileOff", connected: state.agreed };
  // Without the yes they stayed there by mistake: the button takes them out once more.
  if (live.hooksInstalled) return { said: live.hooksAgreed ? "connected" : "hooksLeft", connected: true };
  return { said: live.hooksAgreed ? "notThere" : "notAgreed", connected: live.hooksAgreed };
}

/** Whether the state can change without a click here: only then it is asked again every second. */
export const changesByItself = (state: ClawdstageState): boolean => state.enabled || (state.phase !== "off" && state.phase !== "failed");

/** `3:07`, `1:02:09`: as Discord counts beside the card. */
export function elapsed(startedAt: number, now: number): string {
  const secs = Math.max(0, Math.floor((now - startedAt) / 1000));
  const two = (n: number) => String(n).padStart(2, "0");
  const [h, m, s] = [Math.floor(secs / 3600), Math.floor(secs / 60) % 60, secs % 60];
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
}

/** What `reportSeconds` can be set to; a value set elsewhere stays in the list. */
export const reportChoices = (current: number): number[] => [...new Set([10, 20, 60, 120, current])].sort((a, b) => a - b);

/** What `hideIdleMinutes` can be set to, 0 (until Claude Code closes) first; a value set elsewhere stays in the list. */
export const idleChoices = (current: number): number[] => [...new Set([0, 5, 30, current])].sort((a, b) => a - b);

export type ProjectRow = { kind: "seen"; project: ClawdstageProject } | { kind: "hidden"; entry: string };

/**
 * One row, one button: a project the card may name can be hidden, an entry of
 * the hidden list can be taken off it. A hidden project is not listed twice:
 * the entry that hides it (its path, its name or a folder above) is there.
 */
export function projectRows(live: ClawdstageLive): ProjectRow[] {
  const seen = live.projects.filter((project) => !project.hidden).map((project): ProjectRow => ({ kind: "seen", project }));
  return [...seen, ...live.hidden.map((entry): ProjectRow => ({ kind: "hidden", entry }))];
}

/** The parts of the card that are switches, in the order they stand on it. */
export const CARD_PARTS = ["showProject", "showFolder", "showFile", "showAgents", "showVerb", "showTimer"] as const satisfies ReadonlyArray<keyof ClawdstageCardSettings>;

/** Empty is ClawdStage's own application; Discord's ids have 17 to 20 digits. */
export const validApplicationId = (text: string): boolean => /^(\d{17,20})?$/.test(text.trim());

/** The line under the switch of the project's button; `null` while that is off. */
export function projectPageOf(card: ClawdstageCardSettings, live: ClawdstageLive | null): ClawdstageProjectPage | "needsName" | "notAsked" | null {
  if (!card.projectButton) return null;
  return card.showProject ? (live?.projectPage ?? "notAsked") : "needsName";
}

/** The user's own button as it stands in the two fields. */
export interface OwnButton {
  label: string;
  url: string;
}

/**
 * The address as a browser would send it, in the characters a button may have;
 * `null` for one that ClawdStage would refuse whatever its length. The last
 * word is ClawdStage's.
 */
export function buttonUrl(text: string): string | null {
  let url: URL;
  try {
    url = new URL(text.trim());
  } catch {
    return null;
  }
  // The card is public, and so would be a password.
  if (url.protocol !== "https:" || url.username !== "" || url.password !== "") return null;
  if (!/^[\w-]+(\.[\w-]+)*$/.test(url.hostname) || url.port === "0") return null;
  const href = url.href.replace(/[^\w\-.~:/?#@!$&'()*+,;=%]/g, encodeURIComponent);
  return /%(?![\da-f]{2})|#.*#/i.test(href) ? null : href;
}

/** 2 to 32 UTF-16 units, as Discord counts, and as `length` does. */
export function validButtonLabel(text: string): boolean {
  const label = text.trim();
  return label.length >= 2 && label.length <= 32 && !/\p{Cc}/u.test(label);
}

/** The text a button has as long as the user writes none: in English like the rest of the card. */
function labelFor(url: string): string {
  const good = buttonUrl(url);
  if (good === null) return "";
  return /^(www\.)?github\.com$/.test(new URL(good).hostname) ? "My GitHub" : "My website";
}

/** Only nothing, or the text that came by itself with the address `before`, gives way to the one for `url`. */
export function namedButton({ label, url }: OwnButton, before: string): OwnButton {
  const own = label.trim();
  return { label: own === "" || own === labelFor(before) ? labelFor(url) : label, url };
}

/**
 * What to send for the two fields, always all three settings together, or why
 * nothing can be sent yet. Both empty takes the button back; with a text of
 * the user's own the one with `savedUrl` stays on the card until then.
 */
export function ownButtonChange(typed: OwnButton, savedUrl: string): { send: Required<Pick<ClawdstageCardChanges, "customButton" | "customButtonLabel" | "customButtonUrl">> } | { wait: "needsUrl" | "stillThere" | "badUrl" | "longUrl" | "badLabel" } {
  const label = typed.label.trim();
  if (typed.url.trim() === "") return label === "" ? { send: { customButton: false, customButtonLabel: "", customButtonUrl: "" } } : { wait: savedUrl === "" ? "needsUrl" : "stillThere" };
  const url = buttonUrl(typed.url);
  if (url === null) return { wait: "badUrl" };
  if (url.length > 512) return { wait: "longUrl" };
  return validButtonLabel(label) ? { send: { customButton: true, customButtonLabel: label, customButtonUrl: url } } : { wait: "badLabel" };
}
