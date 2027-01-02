import { formatCount } from "@/i18n";

/** A count that grows while something is read: it keeps the room of the number it grows towards, so the line stands still. */
export function Growing({ count, room }: { count: number; room: string | null }) {
  return (
    <span className="inline-grid justify-items-end">
      <span className="col-start-1 row-start-1">{formatCount(count)}</span>
      {room === null ? null : (
        <span aria-hidden className="invisible col-start-1 row-start-1">
          {room}
        </span>
      )}
    </span>
  );
}
