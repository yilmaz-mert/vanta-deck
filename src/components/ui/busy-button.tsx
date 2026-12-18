import type { ReactNode } from "react";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button, type ButtonProps } from "@/components/ui/button";
import { useSteady } from "@/lib/use-steady";

/**
 * A button whose work can take a moment. The label never changes while it runs, only the icon turns
 * into the loader, and only for work that lasts (`useSteady`): the button keeps its width and a quick
 * job does not blink. `aria-busy` tells a screen reader what the label no longer says.
 */
export function BusyButton({ busy, icon, children, ...props }: ButtonProps & { busy: boolean; icon: ReactNode }) {
  const steady = useSteady(busy);
  return (
    <Button aria-busy={busy || undefined} {...props}>
      {steady ? <VantaLoader size={16} tone="mono" /> : icon}
      {children}
    </Button>
  );
}
