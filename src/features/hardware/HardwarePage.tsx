import { CircleAlert } from "lucide-react";
import { useEffect } from "react";
import { loadHardware, useHardware, useLiveHardware } from "@/app/hardware";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { PageHeader } from "@/components/ui/page-header";
import { useT } from "@/i18n";
import { ControlPanel, Failure, Strips } from "./ControlPanel";
import { FanSection } from "./FanSection";
import { LiveCards } from "./LiveCards";
import { RemovePanel, SetupCard } from "./ServicePanels";

/**
 * Donanım & Fanlar: live temperatures and speeds, which need nothing, and fan
 * control, which needs the service.
 */
export function HardwarePage() {
  const m = useT();
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader title={m.shell.pages.hardware} description={m.hardware.description} />
      <Content />
    </div>
  );
}

function Content() {
  const m = useT();
  const t = m.hardware;
  useLiveHardware();
  const state = useHardware((s) => s.state);
  const loadError = useHardware((s) => s.loadError);
  const telemetry = useHardware((s) => s.telemetry);

  useEffect(() => {
    void loadHardware();
    // Another program may have started or stopped the service meanwhile.
    const onFocus = () => void loadHardware();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, []);

  if (state === null) {
    return loadError === null ? (
      <p className="flex items-center gap-3 py-10 text-[13px] text-muted-foreground" role="status">
        <VantaLoader size={20} />
        {t.loading}
      </p>
    ) : (
      <EmptyState className="mt-6" icon={CircleAlert} title={t.loadFailed} description={loadError}>
        <Button className="mt-5" onClick={() => void loadHardware()}>
          {m.common.retry}
        </Button>
      </EmptyState>
    );
  }

  const installed = state.status.state !== "notInstalled";
  const live = telemetry?.service ?? null;
  return (
    <div className="mt-6 flex flex-col gap-4">
      {installed ? <ControlPanel state={state} live={live} /> : null}
      <Failure />
      <Strips state={state} live={live} />
      {telemetry === null ? (
        <p className="flex items-center gap-3 py-6 text-[13px] text-muted-foreground" role="status">
          <VantaLoader size={20} />
          {t.loading}
        </p>
      ) : (
        <LiveCards telemetry={telemetry} />
      )}
      {installed ? (
        <>
          <FanSection state={state} telemetry={telemetry} />
          <RemovePanel />
        </>
      ) : (
        <SetupCard pawnioVersion={state.pawnioVersion} />
      )}
    </div>
  );
}
