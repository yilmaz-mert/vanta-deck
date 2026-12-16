import { ToggleRow } from "@/components/ui/toggle-row";
import { useT } from "@/i18n";
import { setStartOnBoot, useHardwarePage } from "./hardware-store";

/** Off until the user asks for it. The same switch in the settings and where the service is off. */
export function StartWithWindows({ on }: { on: boolean }) {
  const t = useT().settings.services;
  const busy = useHardwarePage((s) => s.busy !== null);
  return <ToggleRow title={t.startOnBoot} hint={t.startOnBootHint.hardware} checked={on} disabled={busy} onChange={(next) => void setStartOnBoot(next)} />;
}
