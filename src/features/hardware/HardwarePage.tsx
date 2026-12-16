import { CircleAlert } from "lucide-react";
import { useEffect, useMemo } from "react";
import { loadHardware, useHardware, useLiveHardware } from "@/app/hardware";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { PageHeader } from "@/components/ui/page-header";
import { Switch } from "@/components/ui/switch";
import { useT } from "@/i18n";
import { FanArea } from "./FanArea";
import { useShownHardware } from "./hardware-store";
import { fanRows } from "./hardware-view";
import { LiveCards } from "./LiveCards";
import { Notices } from "./Notices";
import { RemovePanel, SetupCard } from "./ServicePanels";
import { TopBar } from "./TopBar";

/**
 * Donanım & Fanlar: live temperatures and speeds, which need nothing, and fan
 * control, which needs the service.
 */
export function HardwarePage() {
  const m = useT();
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader title={m.shell.pages.hardware} description={m.hardware.description} actions={<DetailSwitch />} />
      <Content />
    </div>
  );
}

function DetailSwitch() {
  const t = useT().hardware;
  const on = useUiStore((s) => s.prefs.hardwareDetails);
  const set = useUiStore((s) => s.setHardwareDetails);
  return (
    <div className="flex items-center gap-2.5 text-[13px] text-muted-foreground" title={t.detailsHint}>
      <span aria-hidden>{t.details}</span>
      <Switch checked={on} aria-label={t.detailsHint} onCheckedChange={set} />
    </div>
  );
}

/** Reads what somebody changes, not what is measured: only the numbers themselves are drawn every second. */
function Content() {
  const m = useT();
  const t = m.hardware;
  useLiveHardware();
  const state = useShownHardware();
  const loadError = useHardware((s) => s.loadError);
  const sockets = useHardware((s) => s.sockets);
  const stale = useHardware((s) => s.stale);
  const rows = useMemo(() => (state === null ? [] : fanRows(state, sockets)), [state, sockets]);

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
  return (
    <div data-stale={stale ? "" : undefined} className="group/hardware mt-6 flex flex-col gap-4">
      {installed ? <TopBar state={state} rows={rows} /> : null}
      <Notices state={state} />
      <LiveCards />
      {installed ? (
        <>
          <FanArea state={state} rows={rows} />
          <RemovePanel />
        </>
      ) : (
        <SetupCard pawnioVersion={state.pawnioVersion} />
      )}
    </div>
  );
}
