import { Info, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useId } from "react";
import { useAutomation, useAutomationStatus } from "@/app/automation";
import { saveGameMode, setGameMode, useGameMode } from "@/app/game-mode";
import { dpiAvailable, fansAvailability, overlaps } from "@/app/game-mode-view";
import { useFreshHardware } from "@/app/hardware";
import { loadServices } from "@/app/network-services";
import { useUiStore } from "@/app/ui-store";
import { ruleDisplayName } from "@/app/automation-copy";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Select } from "@/components/ui/select";
import { StatusDot } from "@/components/ui/status-dot";
import { Switch } from "@/components/ui/switch";
import { ToggleRow } from "@/components/ui/toggle-row";
import { openHub } from "@/features/maintenance-hub/hub-store";
import { useT } from "@/i18n";
import { Dot } from "@/i18n/rich";
import { powerPlanName } from "@/lib/power-plan";
import type { GameModeDpi, GameModeFan, GameModePart, GameModeSettings } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { OnFor, PART_ICON } from "./OnFor";
import { useServicesNow } from "./use-services";

/** The "leave it alone" choice of every select. */
const LEAVE = "leave";
const FANS: readonly GameModeFan[] = ["silent", "balanced", "gaming", "max"];
/** Shown until Rust answers (the controls wait). */
const DEFAULTS: GameModeSettings = { autoOnLaunch: false, pauseDownloads: true, highPerformance: true, fanProfile: "gaming", dpi: "leave" };

/**
 * Settings → Kütüphane → Oyun modu (`data-setting="game-mode"`). The master
 * switch, "turn on when a game starts" and one row per part, each with a
 * select whose "Dokunma" leaves that part of the PC alone. A part that cannot
 * act on this PC is greyed with the reason.
 */
export function GameModeSection() {
  const m = useT();
  const t = m.gameMode;
  const s = t.section;
  const view = useGameMode((st) => st.view);
  const switching = useGameMode((st) => st.switching);
  const rules = useAutomation((st) => st.rules);
  const plan = useAutomation((st) => st.status?.powerPlan ?? null);
  useAutomationStatus();
  const openSettings = useUiStore((u) => u.openSettings);
  const services = useServicesNow();
  useFreshHardware();
  useEffect(() => void loadServices(), []);

  const settings = view?.settings ?? DEFAULTS;
  const ready = view !== null;
  const on = view?.on === true;
  const powerOk = view?.highPerformanceAvailable ?? true;
  const fans = fansAvailability(services);
  const dpiOk = dpiAvailable(services);
  const planName = powerPlanName(plan);
  const save = (patch: Partial<GameModeSettings>) => void saveGameMode(patch);
  const leave = { value: LEAVE, label: t.choices.leave };

  const servicesLink = (
    <button
      type="button"
      onClick={() => openSettings("services", "hardware-service")}
      className="rounded font-medium text-brand outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
    >
      {s.services}
    </button>
  );
  const fansHint =
    fans === "ok" ? (
      s.fansHint
    ) : fans === "bios" ? (
      s.fansBios
    ) : (
      <>
        {fans === "notInstalled" ? s.fansNotInstalled : s.fansStopped} {servicesLink}
      </>
    );

  return (
    <Panel data-setting="game-mode">
      <PanelHeader
        title={t.title}
        aside={
          <span className="flex items-center gap-3">
            <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
              <StatusDot tone={on ? "ok" : "idle"} />
              {on ? (
                <>
                  <span>
                    {t.on}
                    <Dot />
                    <span className="numeric">
                      <OnFor since={view.since} />
                    </span>
                  </span>
                </>
              ) : (
                t.off
              )}
            </span>
            <Switch checked={on} disabled={!ready || switching} onCheckedChange={(next) => void setGameMode(next)} aria-label={t.title} />
          </span>
        }
      />
      <div className="px-5 pt-1 pb-5">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{s.body}</p>

        <div className="mt-4">
          <ToggleRow title={s.auto} hint={s.autoHint} checked={settings.autoOnLaunch} disabled={!ready} onChange={(autoOnLaunch) => save({ autoOnLaunch })} />
        </div>

        <p className="mt-5 border-t border-hairline pt-4 text-[12px] font-medium text-faint">{s.whileOn}</p>
        <ul className="mt-1">
          <Row part="downloads" title={t.parts.downloads} hint={s.downloadsHint}>
            <Select
              aria-label={t.parts.downloads}
              disabled={!ready}
              value={settings.pauseDownloads ? "pause" : LEAVE}
              onValueChange={(v) => save({ pauseDownloads: v === "pause" })}
              options={[{ value: "pause", label: t.choices.pause }, leave]}
            />
          </Row>
          <Row part="power" title={t.parts.power} off={!powerOk} hint={!powerOk ? s.powerMissing : planName && !on ? s.powerHintNow(planName) : s.powerHint}>
            <Select
              aria-label={t.parts.power}
              disabled={!ready || !powerOk}
              value={settings.highPerformance && powerOk ? "high" : LEAVE}
              onValueChange={(v) => save({ highPerformance: v === "high" })}
              options={[{ value: "high", label: t.choices.highPerformance }, leave]}
            />
          </Row>
          <Row part="fans" title={t.parts.fans} off={fans !== "ok"} hint={fansHint}>
            <Select
              aria-label={t.parts.fans}
              disabled={!ready || fans !== "ok"}
              value={fans === "ok" ? (settings.fanProfile ?? LEAVE) : LEAVE}
              onValueChange={(v) => save({ fanProfile: FANS.find((f) => f === v) ?? null })}
              options={[...FANS.map((f) => ({ value: f, label: t.choices.fans[f] })), leave]}
            />
          </Row>
          <Row
            part="dpi"
            title={t.parts.dpi}
            off={!dpiOk}
            hint={dpiOk ? s.dpiHint : s.dpiNotInstalled}
            warning={dpiOk && settings.dpi !== "leave" ? s.dpiWarning : null}
          >
            <Select
              aria-label={t.parts.dpi}
              disabled={!ready || !dpiOk}
              value={dpiOk ? settings.dpi : LEAVE}
              onValueChange={(v) => save({ dpi: v === "stop" || v === "light" ? (v satisfies GameModeDpi) : "leave" })}
              options={[leave, { value: "stop", label: t.choices.dpi.stop }, { value: "light", label: t.choices.dpi.light }]}
            />
          </Row>
          <Row part="notices" title={t.parts.notices} hint={s.noticesHint}>
            <p className="px-3 text-[13px] text-muted-foreground">{s.noticesAlways}</p>
          </Row>
        </ul>
        {overlaps(settings, rules).map(({ part, rules: names }) => (
          <p key={part} className="mt-3 flex items-start gap-2 text-[12px] leading-relaxed text-muted-foreground">
            <Info className="mt-0.5 size-3.5 shrink-0 text-faint" aria-hidden />
            <span>
              {s.overlap(names.map((n) => `"${ruleDisplayName(n)}"`).join(", "), s.overlapWhat[part])}{" "}
              <button
                type="button"
                onClick={() => openHub("automation")}
                className="rounded font-medium text-brand outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
              >
                {s.rules}
              </button>
            </span>
          </p>
        ))}
        {on ? <p className="mt-3 text-[12px] leading-relaxed text-faint">{s.nextTime}</p> : null}
      </div>
    </Panel>
  );
}

function Row({
  part,
  title,
  hint,
  warning = null,
  off = false,
  children,
}: {
  part: GameModePart | "notices";
  title: string;
  hint: ReactNode;
  warning?: string | null;
  off?: boolean;
  children: ReactNode;
}) {
  const id = useId();
  const Icon = PART_ICON[part];
  return (
    <li className="flex items-center gap-4 border-b border-hairline py-3 last:border-b-0" aria-labelledby={id}>
      <Icon className={cn("size-4 shrink-0", off ? "text-faint" : "text-muted-foreground")} aria-hidden />
      <div className="min-w-0 flex-1">
        <p id={id} className={cn("text-[13px] font-medium", off ? "text-muted-foreground" : "text-foreground")}>
          {title}
        </p>
        <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">{hint}</p>
        {warning ? (
          <p className="mt-1 flex items-center gap-1.5 text-[12px] text-warning">
            <TriangleAlert className="size-3.5 shrink-0" aria-hidden />
            {warning}
          </p>
        ) : null}
      </div>
      <div className="w-[200px] shrink-0">{children}</div>
    </li>
  );
}
