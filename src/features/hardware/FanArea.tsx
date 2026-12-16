import { Play } from "lucide-react";
import { type RefObject, useLayoutEffect, useRef, useState } from "react";
import { useHardware } from "@/app/hardware";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Drawer } from "@/components/ui/drawer";
import { Panel } from "@/components/ui/panel";
import { useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import type { HardwareState } from "@/lib/tauri";
import { FanDialogs } from "./FanDialogs";
import { FanInspector } from "./FanInspector";
import { FanList, FanListSkeleton } from "./FanList";
import { profileName } from "./fan-text";
import { startHardware, useHardwarePage } from "./hardware-store";
import { BOARD, fanName, type FanRow, firstFan, profileOf, sceneOf } from "./hardware-view";
import { RepairButton } from "./Notices";
import { StartWithWindows } from "./StartWithWindows";

/** From here on the list and a fan's settings stand side by side (`@4xl`); below, the settings are a drawer. */
const SIDE_BY_SIDE = 896;

function useWide(): [RefObject<HTMLDivElement | null>, boolean] {
  const ref = useRef<HTMLDivElement>(null);
  const [wide, setWide] = useState(true);
  useLayoutEffect(() => {
    const element = ref.current;
    if (element === null) return;
    const look = () => setWide(element.clientWidth >= SIDE_BY_SIDE);
    look();
    const observer = new ResizeObserver(look);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  return [ref, wide];
}

/** The fans of an installed service, or why there are none to see. */
export function FanArea({ state, rows }: { state: HardwareState; rows: readonly FanRow[] }) {
  const answer = useHardware((s) => s.answer);
  const scene = sceneOf(state, answer);
  if (scene === "stopped" || scene === "silent") return <OffPanel state={state} silent={scene === "silent"} />;
  return <Fans state={state} rows={rows} starting={scene === "starting"} />;
}

function Fans({ state, rows, starting }: { state: HardwareState; rows: readonly FanRow[]; starting: boolean }) {
  const t = useT().hardware.fan;
  const [box, wide] = useWide();
  const selected = useHardwarePage((s) => s.selected);
  const drawer = useHardwarePage((s) => s.drawer);
  const closeDrawer = useHardwarePage((s) => s.closeDrawer);
  // Where there is room beside the list, it is never empty.
  const picked = rows.find((fan) => fan.id === selected) ?? (wide ? firstFan(rows) : undefined);
  return (
    <div ref={box} className={wide ? "grid grid-cols-[minmax(0,1fr)_clamp(460px,48%,560px)] items-start gap-4" : "grid"}>
      {starting ? <FanListSkeleton /> : <FanList rows={rows} selected={wide || drawer ? (picked?.id ?? null) : null} />}
      {wide ? (
        <Panel className="@container sticky top-4 min-h-[580px]">
          {starting ? (
            <VantaLoader size={20} className="m-auto" />
          ) : picked === undefined ? (
            <p className="m-auto p-5 text-[13px] text-muted-foreground">{t.pick}</p>
          ) : (
            <FanInspector fan={picked} rows={rows} state={state} />
          )}
        </Panel>
      ) : (
        <Drawer open={drawer && picked !== undefined && !starting} onClose={closeDrawer} title={picked === undefined ? "" : fanName(picked)}>
          {picked === undefined ? null : <FanInspector fan={picked} rows={rows} state={state} onClose={closeDrawer} />}
        </Drawer>
      )}
      <FanDialogs rows={rows} profile={state.activeProfile} />
    </div>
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
          <h2 className="text-[15px] font-medium text-foreground">{silent ? t.silentTitle : t.title}</h2>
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
