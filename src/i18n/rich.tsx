import { Fragment, type ReactNode } from "react";

/**
 * A dictionary text with `{name}` slots filled by React nodes, for sentences
 * that style a part (a `numeric` figure, an emphasized name) while each
 * language keeps its own word order.
 */
export function Rich({ text, values }: { text: string; values: Record<string, ReactNode> }) {
  const parts = text.split(/\{(\w+)\}/);
  return <>{parts.map((part, i) => (i % 2 === 1 ? <Fragment key={i}>{values[part] ?? part}</Fragment> : part))}</>;
}
