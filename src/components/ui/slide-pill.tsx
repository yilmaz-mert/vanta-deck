import { motion } from "framer-motion";
import { cn } from "@/lib/utils";

/** Soft: it arrives in about a quarter of a second and does not visibly overshoot. */
const SPRING = { type: "spring", stiffness: 480, damping: 36, mass: 0.8 } as const;

/**
 * The background of the picked item in a list or a row of radios. Only the
 * picked item renders one; it slides there from the item picked before.
 *
 * It has to pass *under* the labels on its way: every item is `relative`
 * without a z-index, what is written on it is `relative z-10`, and the list is
 * a stacking context (`isolate`).
 */
export function SlidePill({
  group,
  value,
  radius,
  className,
  mask,
}: {
  /** One per list (`useId`). */
  group: string;
  /** The choice. Only its change slides; a list that moves or resizes takes the pill along at once. */
  value: string;
  /** Of what it fills, in px (`lib/radius`): a number, or it cannot keep its corners while it slides. */
  radius: number;
  className: string;
  /** An image whose alpha shapes the pill (a brush stroke), stretched over it: `url(…)`. */
  mask?: string | undefined;
}) {
  return (
    <motion.span
      aria-hidden
      layoutId={group}
      layoutDependency={value}
      transition={SPRING}
      // In `style`: framer-motion then corrects it while the width changes.
      style={mask === undefined ? { borderRadius: radius } : { borderRadius: radius, maskImage: mask, maskSize: "100% 100%", maskRepeat: "no-repeat" }}
      className={cn("pointer-events-none absolute inset-0", className)}
    />
  );
}
