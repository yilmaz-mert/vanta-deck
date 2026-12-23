import { Fragment, type ReactNode } from "react";

/** The " · " between two facts: the interface face alone sets it too tight at 12 px. */
export function Dot() {
  return <span className="mx-1"> · </span>;
}

/** A text of facts joined with " · ". */
export function Dotted({ text }: { text: string }) {
  return (
    <>
      {text.split(" · ").map((part, i) => (
        <Fragment key={i}>
          {i > 0 ? <Dot /> : null}
          {part}
        </Fragment>
      ))}
    </>
  );
}

/**
 * A dictionary text with `{name}` slots filled by React nodes, for sentences
 * that style a part (a `numeric` figure, an emphasized name) while each
 * language keeps its own word order.
 */
export function Rich({ text, values }: { text: string; values: Record<string, ReactNode> }) {
  const parts = text.split(/\{(\w+)\}/);
  return <>{parts.map((part, i) => (i % 2 === 1 ? <Fragment key={i}>{values[part] ?? part}</Fragment> : <Dotted key={i} text={part} />))}</>;
}
