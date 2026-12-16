import { Check, SlidersHorizontal, Undo2, X } from "lucide-react";
import { type CSSProperties, useEffect, useId, useRef, useState } from "react";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Segmented } from "@/components/ui/segmented";
import { useT } from "@/i18n";
import { formatWholePercent } from "@/lib/format";
import type { FanProfile, FanSettings, HardwareReadings } from "@/lib/tauri";
import { CurveEditor } from "./CurveEditor";
import { setFan, useHardwarePage } from "./hardware-store";
import { dutyAt, fanName, type FanRow, sameSettings, sourceOf, sourceTemp, withSource } from "./hardware-view";

/**
 * How one fan behaves in the chosen profile. Nothing reaches the fan before
 * "apply": a curve half way through a drag is nobody's wish. Mounted anew for
 * every fan, profile and mode.
 */
export function FanEditor({ fan, profile, readings }: { fan: FanRow; profile: FanProfile; readings: HardwareReadings }) {
  const m = useT();
  const t = m.hardware;
  const e = t.editor;
  const busy = useHardwarePage((s) => s.busy);
  const select = useHardwarePage((s) => s.select);
  const [draft, setDraft] = useState<FanSettings | null>(null);
  const panel = useRef<HTMLDivElement>(null);
  const settings = draft ?? fan.settings;
  const { mode } = settings;
  const changed = draft !== null && !sameSettings(draft, fan.settings);
  const names: Partial<Record<string, string>> = t.profiles;
  const patch = (next: Partial<FanSettings>) => setDraft({ ...settings, ...next });

  // It opens below the cards, perhaps below the window's edge. Braces: newer WebView2 returns a Promise here, which React would take for a clean-up.
  useEffect(() => {
    void panel.current?.scrollIntoView({ block: "nearest" });
  }, []);

  const source = sourceOf(settings);
  // Where the service has the fan on its curve; with a source not applied yet, the sensor itself.
  const temp = (source === sourceOf(fan.settings) && fan.status?.control === "curve" ? fan.status.tempC : null) ?? sourceTemp(source, readings);

  return (
    <div ref={panel}>
      <Panel>
        <PanelHeader
          icon={SlidersHorizontal}
          title={e.title(fanName(fan), names[profile.id] ?? profile.name)}
          aside={
            <Button size="icon" variant="ghost" className="-mr-2" aria-label={e.close} title={e.close} onClick={() => select(null)}>
              <X aria-hidden />
            </Button>
          }
        />
        <p className="px-5 text-[12px] text-muted-foreground">{fan.custom ? e.own : e.shared}</p>

        {mode.kind === "bios" ? <p className="px-5 pt-4 text-[13px] text-foreground">{e.bios}</p> : null}

        {mode.kind === "fixed" ? (
          <div className="grid max-w-[640px] gap-5 px-5 pt-5">
            <Range label={e.duty} value={mode.duty} min={0} max={100} format={formatWholePercent} onChange={(duty) => patch({ mode: { kind: "fixed", duty } })} />
            <Range label={e.minDuty} hint={e.minDutyHint} value={settings.minDuty} min={0} max={100} format={formatWholePercent} onChange={(minDuty) => patch({ minDuty })} />
          </div>
        ) : null}

        {mode.kind === "curve" ? (
          <div className="grid gap-x-8 gap-y-6 px-5 pt-4 @4xl:grid-cols-[minmax(0,1fr)_300px]">
            <CurveEditor
              points={mode.points}
              minDuty={settings.minDuty}
              now={temp === null ? null : { temp, duty: Math.max(settings.minDuty, dutyAt(mode.points, temp)) }}
              onChange={(points) => patch({ mode: { kind: "curve", points } })}
            />
            <div className="flex flex-col gap-5">
              <div>
                <p className="mb-2 text-[12px] text-faint">{e.source}</p>
                <Segmented label={e.source} options={e.sources} value={source} onChange={(next) => setDraft(withSource(settings, next))} />
                <p className="mt-2 text-[12px] leading-relaxed text-muted-foreground">{e.sourceHint}</p>
              </div>
              <Range label={e.hysteresis} hint={e.hysteresisHint} value={settings.hysteresisC} min={0} max={20} format={(v) => `${v} °C`} onChange={(hysteresisC) => patch({ hysteresisC })} />
              <Range label={e.smoothing} hint={e.smoothingHint} value={settings.smoothingSecs} min={0} max={60} format={m.common.seconds} onChange={(smoothingSecs) => patch({ smoothingSecs })} />
              <Range label={e.minDuty} hint={e.minDutyHint} value={settings.minDuty} min={0} max={100} format={formatWholePercent} onChange={(minDuty) => patch({ minDuty })} />
            </div>
          </div>
        ) : null}

        <div className="mt-5 flex flex-wrap items-center gap-2 border-t border-hairline px-5 py-3.5">
          <Button
            size="sm"
            variant="primary"
            disabled={!changed || busy !== null}
            onClick={() => void setFan(fan.id, settings).then((done) => (done ? setDraft(null) : undefined))}
          >
            {busy === "fan" ? <VantaLoader size={16} tone="mono" /> : <Check aria-hidden />}
            {busy === "fan" ? e.applying : e.apply}
          </Button>
          <Button size="sm" variant="ghost" disabled={!changed || busy !== null} onClick={() => setDraft(null)}>
            {e.discard}
          </Button>
          {changed ? <p className="text-[12px] text-muted-foreground">{e.unsaved}</p> : null}
          {fan.custom ? (
            <Button size="sm" variant="ghost" className="ml-auto" disabled={busy !== null} onClick={() => void setFan(fan.id, null).then((done) => (done ? setDraft(null) : undefined))}>
              <Undo2 aria-hidden />
              {e.useShared}
            </Button>
          ) : null}
        </div>
      </Panel>
    </div>
  );
}

/** A slider with its value in words. */
function Range({
  label,
  hint,
  value,
  min,
  max,
  format,
  onChange,
}: {
  label: string;
  hint?: string;
  value: number;
  min: number;
  max: number;
  format: (value: number) => string;
  onChange: (value: number) => void;
}) {
  const id = useId();
  return (
    <div>
      <div className="flex items-baseline justify-between gap-4">
        <label htmlFor={id} className="text-[12px] text-faint">
          {label}
        </label>
        <span className="numeric text-[13px] text-foreground">{format(value)}</span>
      </div>
      <input
        id={id}
        type="range"
        min={min}
        max={max}
        value={value}
        aria-valuetext={format(value)}
        {...(hint === undefined ? {} : { "aria-describedby": `${id}-hint` })}
        onChange={(event) => onChange(Number(event.target.value))}
        style={{ "--share": (value - min) / (max - min) } as CSSProperties}
        className="slider mt-1.5 block w-full cursor-pointer rounded-full outline-none focus-visible:ring-2 focus-visible:ring-ring"
      />
      {hint === undefined ? null : (
        <p id={`${id}-hint`} className="mt-1.5 text-[12px] leading-relaxed text-muted-foreground">
          {hint}
        </p>
      )}
    </div>
  );
}
