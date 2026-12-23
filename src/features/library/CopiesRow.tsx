import { type ReactNode, useState } from "react";
import { attemptDone, formatPlaytime, useLibrary } from "@/app/library";
import { Button } from "@/components/ui/button";
import { getT, useT } from "@/i18n";
import { type CopiesRow as Row, copiesRow } from "@/lib/copies";
import { sourceName } from "@/lib/stores";
import { type Game, ipc, type OtherCopy, type PlaytimePart } from "@/lib/tauri";

/**
 * The game's other copies: the question whether their time is added up, or
 * what was answered. It comes with the game, and every state is as high as
 * the others, so an answer moves nothing.
 */
export function CopiesRow({ game }: { game: Game }) {
  const c = useT().library.copies;
  const [saving, setSaving] = useState(false);
  const row = copiesRow(game.copies);
  if (row === null) return null;

  const answer = async (same: boolean) => {
    setSaving(true);
    const stored = await attemptDone(getT().library.copies.failed, () => ipc.library.answerCopies(game.id, row.others, same));
    // The buttons stay quiet until the page shows the answer.
    if (stored) await useLibrary.getState().refresh();
    setSaving(false);
  };
  const button = (label: string, same: boolean, variant: "secondary" | "ghost", title?: string) => (
    <Button variant={variant} size="sm" title={title} disabled={saving} onClick={() => void answer(same)}>
      {label}
    </Button>
  );

  return (
    <div data-copies={row.kind} className="mt-auto flex h-20 flex-col justify-center gap-0.5 border-t border-hairline px-5 text-[12px] leading-[18px] text-muted-foreground">
      {row.kind === "offer" ? (
        <>
          {/* A line of its own: a long name takes neither the question nor the buttons away. */}
          <Offer row={row} />
          <div className="flex items-center gap-3">
            <p className="min-w-0 flex-1 truncate text-foreground">{c.question}</p>
            <div className="flex shrink-0 items-center gap-1">
              {button(c.addUp, true, "secondary")}
              {button(c.keepApart, false, "ghost")}
            </div>
          </div>
        </>
      ) : (
        <div className="flex items-center gap-3">
          <div className="min-w-0 flex-1">
            {row.kind === "apart" ? (
              <Line text={row.others.length > 1 ? c.apartMany : c.apart} />
            ) : row.parts.length > 1 ? (
              <Parts parts={row.parts} />
            ) : (
              <Line text={c.total} />
            )}
          </div>
          {row.kind === "apart" ? button(c.addUp, true, "ghost") : button(c.separate, false, "ghost", c.separateHint)}
        </div>
      )}
    </div>
  );
}

function Offer({ row }: { row: Extract<Row, { kind: "offer" }> }) {
  const c = useT().library.copies;
  const removed = row.removedSecs === null ? null : formatPlaytime(row.removedSecs);
  // The title says what was taken for the same game; its source which copy that is.
  const named = ({ title, source, removed: gone }: OtherCopy) => {
    const about = [source === "other" ? null : sourceName(source, ""), gone && removed === null ? c.gone : null].filter((word) => word !== null);
    return about.length > 0 ? `${title} (${about.join(", ")})` : title;
  };
  const names = row.copies.map(named).join(", ");
  return <Line text={removed !== null ? c.removed(removed, names) : row.copies.length > 1 ? c.many(names) : c.one(names)} />;
}

/** One line whatever the names are; the rest of it in the hint. */
function Line({ text, children = text }: { text: string; children?: ReactNode }) {
  return (
    <p className="truncate tabular-nums" title={text}>
      {children}
    </p>
  );
}

/** "Steam 101 sa 00 dk · FitGirl 2 sa 00 dk" */
function Parts({ parts }: { parts: readonly PlaytimePart[] }) {
  const l = useT().library;
  const shown = parts.map((part) => {
    const name = sourceName(part.source, l.otherSource);
    return { name: part.removed ? `${name} (${l.copies.gone})` : name, time: formatPlaytime(part.secs) ?? "" };
  });
  return (
    <Line text={shown.map(({ name, time }) => `${name} ${time}`).join(" · ")}>
      {shown.map(({ name, time }, i) => (
        // Two copies may have one name and one time; their order is all they have.
        <span key={i}>
          {i > 0 ? " · " : null}
          {name} <span className="numeric text-foreground">{time}</span>
        </span>
      ))}
    </Line>
  );
}
