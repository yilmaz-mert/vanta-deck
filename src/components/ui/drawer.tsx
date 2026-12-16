/**
 * Drawer (Radix dialog): a panel along the right edge, for what stands beside
 * the content in a wider window. Focus stays inside, Esc and the backdrop close it.
 */
import * as DialogPrimitive from "@radix-ui/react-dialog";
import { motion } from "framer-motion";
import type { ReactNode } from "react";

export function Drawer({ open, onClose, title, children }: { open: boolean; onClose: () => void; /** For screen readers; the content has its own heading. */ title: string; children: ReactNode }) {
  return (
    <DialogPrimitive.Root open={open} onOpenChange={(on) => (on ? undefined : onClose())}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="dialog-overlay fixed inset-0 z-50 bg-scrim" />
        <DialogPrimitive.Content aria-describedby={undefined} className="fixed inset-y-0 right-0 z-50 w-[min(560px,calc(100vw-72px))] outline-none">
          <motion.div
            initial={{ opacity: 0, x: 24 }}
            animate={{ opacity: 1, x: 0 }}
            transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
            className="@container h-full overflow-y-auto border-l border-card-border bg-surface"
          >
            <DialogPrimitive.Title className="sr-only">{title}</DialogPrimitive.Title>
            {children}
          </motion.div>
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}
