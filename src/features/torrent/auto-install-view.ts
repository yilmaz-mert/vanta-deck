/**
 * Pure view rules of "Kur ve unut" (Step 16.17; no Tauri/React import, so
 * `pnpm test` runs them under Node). Rust owns the chain; these only say how
 * a finished download's `AutoInstallView` looks:
 * - `planEffects`: what a plan does after the install, for the running
 *   download's mark and its button.
 * - `chainSteps`: the strip `Kur · Doğrula · Kütüphane · Temizle` (+ `Uyut`),
 *   each step done, running, waiting or where it stopped. `Temizle` shows only
 *   when the setup files are to be deleted, `Uyut` only when sleep was asked.
 * - `chainActions`: the buttons, left to right (the last one is the main one).
 * - `chainTone`: only a chain that stopped is a warning; one that waits for
 *   the repack's own wizard is not.
 * - `chainSentence` / `doneParts`: what the status line says.
 * Which change of stage is announced lives in `lib/auto-install-notice.ts`
 * (the torrents store uses it).
 */
import type { AutoInstallStage, AutoInstallStop, AutoInstallView, InstallPlan } from "../../lib/tauri.ts";

export type PlanEffect = "wipe" | "sleep";

/** What a plan does besides installing, in order. */
export function planEffects(plan: Pick<InstallPlan, "wipeSetup" | "sleepAfter">): PlanEffect[] {
  const effects: PlanEffect[] = [];
  if (plan.wipeSetup) effects.push("wipe");
  if (plan.sleepAfter) effects.push("sleep");
  return effects;
}

export type StepKey = "install" | "verify" | "library" | "clean" | "sleep";
export type StepState = "done" | "now" | "wait" | "stop";

type Chain = Pick<AutoInstallView, "stage" | "stop" | "wipeSetup" | "sleepAfter">;

/** A step of the chain runs: the card shows a loader. */
export const isChainBusy = (stage: AutoInstallStage): boolean =>
  stage === "installing" || stage === "verifying" || stage === "library" || stage === "cleaning";

export function chainSteps(chain: Chain): { key: StepKey; state: StepState }[] {
  const keys: StepKey[] = ["install", "verify", "library"];
  if (chain.wipeSetup) keys.push("clean");
  if (chain.sleepAfter) keys.push("sleep");
  const index = (key: StepKey, fallback: number) => (keys.includes(key) ? keys.indexOf(key) : fallback);
  let at: number;
  let state: StepState;
  switch (chain.stage) {
    case "installing":
      [at, state] = [0, "now"];
      break;
    case "verifying":
      [at, state] = [1, "now"];
      break;
    case "library":
      [at, state] = [2, "now"];
      break;
    case "cleaning":
      [at, state] = [index("clean", 3), "now"];
      break;
    case "done":
      // Sleep comes once every planned install is through: still ahead.
      [at, state] = [index("sleep", keys.length), "wait"];
      break;
    case "stopped":
      [at, state] = [chain.stop === "verifyFailed" ? 1 : 0, "stop"];
      break;
    default:
      // queued, waitingGame, permission, needsWizard: nothing runs yet, the first step waits.
      [at, state] = [0, "wait"];
  }
  return keys.map((key, i) => ({ key, state: i < at ? "done" : i === at ? state : "wait" }));
}

export type ChainAction = "cancel" | "install" | "details" | "watch" | "openGame" | "addToLibrary";

/** The card's buttons, left to right; the last one is the main one. `cancel` only where Rust takes it. */
export function chainActions(chain: Pick<AutoInstallView, "stage" | "stop" | "library" | "gameId">): ChainAction[] {
  switch (chain.stage) {
    case "queued":
    case "waitingGame":
      return ["cancel"];
    case "installing":
    case "verifying":
      return ["watch"];
    case "needsWizard":
      return ["cancel", "install"];
    case "stopped":
      return chain.stop === "verifyFailed" ? ["cancel", "details"] : ["cancel", "install"];
    case "done":
      if (chain.gameId !== null) return ["openGame"];
      return chain.library === "pick" ? ["addToLibrary"] : [];
    default:
      // permission, library, cleaning: a step is under way and cannot be called off.
      return [];
  }
}

/** Amber is for a chain that stopped on a problem; waiting for the wizard is a plain state. */
export const chainTone = (chain: Pick<AutoInstallView, "stage">): "neutral" | "warning" => (chain.stage === "stopped" ? "warning" : "neutral");

export type ChainSentence = Exclude<AutoInstallStage, "stopped"> | AutoInstallStop;

/** Which status line the card shows. */
export function chainSentence(chain: Pick<AutoInstallView, "stage" | "stop">): ChainSentence {
  if (chain.stage !== "stopped") return chain.stage;
  return chain.stop ?? "installFailed";
}

export type DonePart = "added" | "already" | "pick" | "wiped" | "unchecked";

/** What a finished chain did after the install, in order. */
export function doneParts(chain: Pick<AutoInstallView, "library" | "wiped" | "wipeSetup" | "unchecked">): DonePart[] {
  const parts: DonePart[] = [];
  if (chain.library !== null) parts.push(chain.library);
  if (chain.wiped) parts.push("wiped");
  // They were to go, but nothing proved the game whole.
  else if (chain.wipeSetup && chain.unchecked) parts.push("unchecked");
  return parts;
}
