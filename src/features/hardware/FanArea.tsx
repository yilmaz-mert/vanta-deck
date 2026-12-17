import { Play } from "lucide-react";
import { useHardware } from "@/app/hardware";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Panel } from "@/components/ui/panel";
import { useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import type { HardwareState } from "@/lib/tauri";
import { FanDialogs } from "./FanDialogs";
import { FanInspector } from "./FanInspector";
import { FanList, FanListSkeleton } from "./FanList";
import { profileName } from "./fan-text";
import { startHardware, useHardwarePage } from "./hardware-store";
import { BOARD, type FanRow, firstFan, profileOf, sceneOf } from "./hardware-view";
import { RepairButton } from "./Notices";
import { StartWithWindows } from "./StartWithWindows";

/** The fans of an installed service, or why there are none to see. */
export function FanArea({ state, rows }: { state: HardwareState; rows: readonly FanRow[] }) {
  const answer = useHardware((s) => s.answer);
  const scene = sceneOf(state, answer);
  if (scene === "stopped" || scene === "silent") return <OffPanel state={state} silent={scene === "silent"} />;
  return <Fans state={state} rows={rows} starting={scene === "starting"} />;
}

/** The fans as cards, and under them one panel, at every width, for the one that is picked. It is never empty. */
function Fans({ state, rows, starting }: { state: HardwareState; rows: readonly FanRow[]; starting: boolean }) {
  const t = useT().hardware.fan;
  const selected = useHardwarePage((s) => s.selected);
  const picked = rows.find((fan) => fan.id === selected) ?? firstFan(rows);
  return (
    <>
      {starting ? <FanListSkeleton /> : <FanList rows={rows} selected={picked?.id ?? null} />}
      <Panel className="@container min-h-[520px]">
        {starting ? (
          <VantaLoader size={20} className="m-auto" />
        ) : picked === undefined ? (
          <p className="m-auto p-5 text-[13px] text-muted-foreground">{t.pick}</p>
        ) : (
          <FanInspector fan={picked} rows={rows} state={state} />
        )}
      </Panel>
      <FanDialogs rows={rows} profile={state.activeProfile} />
    </>
  );
}

/** In the place of the list: the motherboard has the fans, or nobody answers. */
function OffPanel({ state, silent }: { state: HardwareState; silent: boolean }) {
  const m = useT();
  const t = m.hardware.off;
  const busy = useHardwarePage((s) => s.busy);
  const { status, activeProfile } = state;
  const problem = status.state === "error" ? describeError(status.message, { code: status.code, params: {} }, m) : null;
  return (
    <Panel className="px-5 py-5">
      <div className="flex flex-wrap items-center gap-x-8 gap-y-4">
        <div className="min-w-0 flex-1 basis-[360px]">
          <h2 className="text-[15px] font-semibold tracking-[-0.01em] text-foreground">{silent ? t.silentTitle : t.title}</h2>
          {problem === null ? null : (
            <p role="alert" className="mt-1.5 max-w-[68ch] text-[13px] leading-relaxed text-destructive select-text">
              {problem}
            </p>
          )}
          <p className="mt-1.5 max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">
            {silent ? t.silentBody : `${t.body} ${activeProfile === BOARD ? t.nextBoard : t.next(profileName(m, profileOf(state, activeProfile)))}`}
          </p>
        </div>
        {silent ? (
          <RepairButton label={m.hardware.setup.repair} />
        ) : (
          <Button variant="primary" disabled={busy !== null} onClick={() => void startHardware()}>
            {busy === "start" ? <VantaLoader size={16} tone="mono" /> : <Play aria-hidden />}
            {busy === "start" ? m.hardware.starting : m.hardware.start}
          </Button>
        )}
      </div>
      {silent ? null : (
        <div className="mt-5 border-t border-hairline pt-4">
          <StartWithWindows on={state.startOnBoot} />
        </div>
      )}
    </Panel>
  );
}
