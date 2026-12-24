/**
 * The start with Windows. The truth is the registry: read each time a section
 * that shows the switch opens.
 */
import { useEffect, useState } from "react";
import { notify } from "@/app/notices";
import { getT } from "@/i18n";
import { errorMessage, ipc, type StartWithWindows } from "@/lib/tauri";

export function useStartWithWindows() {
  // `null` until the registry has answered; the switch stays where it is meanwhile.
  const [state, setState] = useState<StartWithWindows | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    ipc
      .startWithWindows()
      .then((now) => live && setState(now))
      .catch((err: unknown) => console.error("start with Windows: read failed", err));
    return () => {
      live = false;
    };
  }, []);

  const change = async (on: boolean) => {
    const before = state;
    setState(on ? "on" : "off");
    setBusy(true);
    try {
      setState(await ipc.setStartWithWindows(on));
    } catch (err) {
      setState(before);
      notify({ tone: "error", title: getT().settings.startup.failed, message: errorMessage(err) });
    } finally {
      setBusy(false);
    }
  };
  return { state, busy, change };
}
