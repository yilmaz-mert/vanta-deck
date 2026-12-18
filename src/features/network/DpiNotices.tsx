import { RefreshCw } from "lucide-react";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Strip } from "@/components/ui/strip";
import { useT } from "@/i18n";
import { installDpi, useDpi } from "./dpi-store";

/** Installs the files and permissions again; also how an update comes. */
export function RepairButton({ label, primary = false }: { label: string; primary?: boolean }) {
  const t = useT().network.dpi;
  const busy = useDpi((s) => s.busy);
  return (
    <Button size="sm" variant={primary ? "primary" : "secondary"} disabled={busy !== null} title={t.setup.repairHint} onClick={() => void installDpi()}>
      {busy === "install" ? <VantaLoader size={16} tone="mono" /> : <RefreshCw aria-hidden />}
      {busy === "install" ? t.setup.installing : label}
    </Button>
  );
}

/** Why the last action failed; stays until the next one. */
export function Failure() {
  const t = useT().network.dpi;
  const failure = useDpi((s) => s.failure);
  if (failure === null) return null;
  return (
    <Strip tone="error" action={failure.repair ? <RepairButton label={t.setup.repair} /> : undefined}>
      <p className="font-medium">{failure.title}</p>
      <p className="text-muted-foreground select-text">{failure.message}</p>
    </Strip>
  );
}
