/**
 * The roadmap shown in Settings → Kısayollar & Sistem. Written by hand: when a step ships, its
 * `state` becomes "done", the next one becomes "current", and a published release gets its own
 * `release` entry in the order it shipped. Nothing is fetched; `scripts/roadmap.test.mjs` checks the
 * shape (one current step, done before current before next, a release entry for package.json's version).
 *
 * No React, no Tauri: the test imports this file directly.
 */

export type StepState = "done" | "current" | "next" | "later";

/** A step's title (and, for current and next, its one-line hint) lives in `settings.core.roadmap`. */
export type StepId =
  | "shell" | "palette" | "tray" | "library" | "cloud" | "torrent"
  | "storage" | "maintenance" | "automation" | "catalog" | "gameExtras" | "mover"
  | "dns" | "dpi" | "fans" | "services"
  | "catalogInstalls" | "settingsWindow" | "pagePolish" | "inkMotion" | "uninstall" | "dodi"
  | "trayStart" | "lessFlicker" | "portrait" | "updater" | "steadyButtons" | "brush"
  | "cloudReinstall" | "playtimeSync" | "gameFirst" | "folderMap" | "coverFlight" | "inkTheme" | "cloudGaps" | "lightPastel" | "accentPicker" | "folderNest" | "noticeHistory" | "playQuiet"
  | "gameTone" | "otherStores" | "gameMode" | "noticeLog" | "installForget" | "freeSpace"
  | "gameStatus" | "folderList" | "lessWork" | "guard" | "inkMarks" | "roadmapView" | "catalogList" | "driveConnect" | "updateAsk" | "clawdstage" | "consentBrand";

export type Step = { kind: "step"; id: StepId; code: string; state: StepState };
/** A published version, placed after the last step it carries. `date` is the tag's day (YYYY-MM-DD). */
export type Release = { kind: "release"; version: string; date: string };
export type Entry = Step | Release;

export type StageId = "foundation" | "care" | "system" | "polish" | "release";

export type Stage = {
  id: StageId;
  /** "Faz 1".."Faz 3" for the architecture's phases; null for the later rounds. */
  phase: number | null;
  /** The step numbers it spans, as written in the docs. */
  span: string;
  from: string;
  to: string;
  entries: ReadonlyArray<Entry>;
};

const step = (id: StepId, code: string, state: StepState = "done"): Step => ({ kind: "step", id, code, state });
const release = (version: string, date: string): Release => ({ kind: "release", version, date });

export const ROADMAP: ReadonlyArray<Stage> = [
  {
    id: "foundation", phase: 1, span: "0–3.6", from: "2026-12-13", to: "2026-12-15",
    entries: [step("shell", "1"), step("palette", "1"), step("tray", "1"), step("library", "2"), step("cloud", "3"), step("torrent", "3.6")],
  },
  {
    id: "care", phase: 2, span: "4–7", from: "2026-12-14", to: "2026-12-15",
    entries: [step("storage", "4"), step("maintenance", "4"), step("automation", "4"), step("catalog", "5"), step("gameExtras", "6.1"), step("mover", "7.1")],
  },
  {
    id: "system", phase: 3, span: "8–10", from: "2026-12-16", to: "2026-12-16",
    entries: [step("dns", "8.1"), step("dpi", "8.2"), step("fans", "9"), step("services", "10.3")],
  },
  {
    id: "polish", phase: null, span: "11–15", from: "2026-12-16", to: "2026-12-18",
    entries: [step("catalogInstalls", "11"), step("settingsWindow", "12"), step("pagePolish", "13"), step("inkMotion", "14"), step("uninstall", "15.9"), step("dodi", "15.7")],
  },
  {
    id: "release", phase: null, span: "16", from: "2026-12-18", to: "",
    entries: [
      step("trayStart", "F10"),
      step("lessFlicker", "16.0c"),
      step("portrait", "16.0d"),
      step("updater", "16.1"),
      release("0.1.0", "2026-12-18"),
      step("steadyButtons", "16.0e"),
      step("brush", "16.2"),
      release("0.1.1", "2026-12-18"),
      step("cloudReinstall", "16.3"),
      step("playtimeSync", "16.4"),
      step("gameFirst", "D2"),
      step("folderMap", "16.5"),
      step("coverFlight", "D4"),
      step("inkTheme", "16.6"),
      step("cloudGaps", "16.7"),
      step("lightPastel", "16.8"),
      step("accentPicker", "16.9"),
      step("folderNest", "16.10"),
      step("noticeHistory", "16.11"),
      step("noticeLog", "16.12"),
      step("gameTone", "16.13"),
      step("otherStores", "16.14"),
      step("playQuiet", "16.15"),
      step("gameMode", "16.16"),
      step("installForget", "16.17"),
      step("freeSpace", "16.18"),
      step("gameStatus", "16.19"),
      step("folderList", "16.20"),
      step("lessWork", "16.21"),
      step("guard", "16.22"),
      step("inkMarks", "16.23"),
      step("roadmapView", "16.24"),
      step("catalogList", "16.25"),
      step("driveConnect", "16.26"),
      release("0.2.0", "2026-12-19"),
      release("0.2.1", "2026-12-20"),
      step("updateAsk", "16.27"),
      release("0.2.2", "2026-12-20"),
      release("0.2.3", "2026-12-20"),
      release("0.2.4", "2026-12-22"),
      release("0.2.5", "2026-12-23"),
      release("0.2.6", "2026-12-24"),
      step("clawdstage", ""),
      release("0.2.7", "2026-12-25"),
      release("0.2.8", "2026-12-25"),
      release("0.2.9", "2026-12-27"),
      step("consentBrand", "", "current"),
    ],
  },
];

export const isStep = (e: Entry): e is Step => e.kind === "step";

/** Where the work is: the one current step and the stage that holds it. */
export function current(roadmap: ReadonlyArray<Stage> = ROADMAP): { stage: Stage; step: Step } | null {
  for (const stage of roadmap) {
    const s = stage.entries.find((e): e is Step => isStep(e) && e.state === "current");
    if (s) return { stage, step: s };
  }
  return null;
}

/** Done and total steps of a stage; "later" ones are not counted. */
export function progress(stage: Stage): { done: number; total: number } {
  const steps = stage.entries.filter(isStep).filter((s) => s.state !== "later");
  return { done: steps.filter((s) => s.state === "done").length, total: steps.length };
}

export const stageState = (stage: Stage): "done" | "current" | "next" => {
  const { done, total } = progress(stage);
  return done === total ? "done" : stage.entries.some((e) => isStep(e) && e.state === "current") ? "current" : "next";
};
