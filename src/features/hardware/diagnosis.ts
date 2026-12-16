/**
 * What to send along when the fans do not do what they should: versions, codes
 * and numbers, the same in every language. Nothing the user typed, no folder
 * and no account. Pure, so `pnpm test` loads it
 * (`scripts/hardware-view.test.mjs`).
 */
import type { HardwareState, HardwareTelemetry } from "@/lib/tauri";

const yes = (on: boolean | undefined): string => (on ? "yes" : "no");
const hex = (n: number): string => `0x${n.toString(16)}`;
const or = (value: number | string | null | undefined, unit = ""): string => (value == null ? "?" : `${typeof value === "number" ? Math.round(value) : value}${unit}`);

/** `telemetry`: one measurement, if there is one. */
export function hardwareDiagnosis(app: string, state: HardwareState, telemetry: HardwareTelemetry | null): string {
  const { status } = state;
  const lines = [
    `Vanta Deck ${app}`,
    `VantaDeckHw: ${status.state}${status.state === "error" ? ` (${status.code})` : ""}`,
    `  version: ${state.updateAvailable ? "another build" : state.serviceVersion}, files missing: ${yes(state.filesMissing)}, starts with Windows: ${yes(state.startOnBoot)}`,
    `  PawnIO: ${state.pawnioVersion ?? "none"}`,
    `  profile: ${state.activeProfile}${state.heldProfile === null ? "" : `, used by a rule: ${state.heldProfile}`}`,
  ];
  const live = telemetry?.service ?? null;
  if (telemetry === null || live === null) return [...lines, "  no measurement from the service"].join("\n");

  const { engine, driver, controlError } = live;
  const problems = [...engine.warnings, ...driver.problems, ...(controlError === null ? [] : [controlError])].map((p) => p.code);
  const doing = [engine.critical && "critical", engine.boostSecsLeft > 0 && "boost", engine.calibration !== null && `calibrating ${engine.calibration.fan}`, engine.paused && "paused"].filter(Boolean);
  lines.push(
    `  running profile: ${live.profile}, driver connected: ${yes(driver.connected)}, now: ${doing.join(", ") || "nothing special"}`,
    `  problems: ${[...new Set(problems)].join(", ") || "none"}`,
    `Temperatures: CPU ${or(telemetry.readings.cpu.tempC, " °C")}, GPU ${telemetry.readings.gpus.map((gpu) => or(gpu.tempC, " °C")).join(" / ") || "none"}`,
    ...telemetry.readings.board.chips.map((chip) => `Chip: ${chip.name}, id ${hex(chip.id)}, revision ${hex(chip.revision)}, at ${hex(chip.baseAddress)}${chip.readOnly ? ", read only" : ""}`),
    "Fan sockets:",
  );
  for (const fan of telemetry.readings.fans) {
    const does = engine.fans[fan.id];
    const measured = live.calibrations[fan.id];
    const label = state.fans.find((other) => other.fanId === fan.id);
    const flags = [fan.controllable ? "" : "read only", fan.cpu ? "CPU" : "", label?.protected ? "protected" : "", label?.hidden ? "hidden" : "", does?.stalled ? "stalled" : ""].filter((flag) => flag !== "");
    lines.push(
      `  ${fan.id} ${fan.label}: ${or(fan.rpm, " RPM")}, ${or(fan.dutyPercent, "%")}` +
        (does === undefined ? "" : `, ${does.control} -> ${or(does.goalDuty ?? does.targetDuty, "%")}, floor ${or(does.floorDuty, "%")}`) +
        (measured === undefined ? "" : measured.connected ? `, calibrated ${measured.minSpinDuty}-100% up to ${measured.maxRpm} RPM` : ", calibrated: nothing connected") +
        (flags.length === 0 ? "" : ` [${flags.join(", ")}]`),
    );
  }
  return lines.join("\n");
}
