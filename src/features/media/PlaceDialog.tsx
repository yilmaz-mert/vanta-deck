import { type FormEvent, useState } from "react";
import { correct, useMedia } from "@/app/media";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Field, Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { ToggleRow } from "@/components/ui/toggle-row";
import { collator, useT } from "@/i18n";
import { ipc, type TitleCard } from "@/lib/tauri";
import type { Placing } from "./EpisodeList";
import { readCount, readYear } from "./media-view";

const NEW = "new";

/** One file: which title, and which episode of it. It starts with where the file is now. */
export function PlaceDialog({ file, season: inSeason, episode: isEpisode, extra: isExtra, title, onClose }: Placing & { title: TitleCard; onClose: () => void }) {
  const t = useT();
  const p = t.media.place;
  const titles = useMedia((s) => s.titles) ?? [];
  const [to, setTo] = useState(title.id);
  const [name, setName] = useState("");
  const [year, setYear] = useState("");
  const [season, setSeason] = useState(inSeason === null ? "" : String(inSeason));
  const [episode, setEpisode] = useState(isEpisode === null ? "" : String(isEpisode));
  const [extra, setExtra] = useState(isExtra);
  const [alike, setAlike] = useState(false);
  const [busy, setBusy] = useState(false);
  const names = collator({ numeric: true, sensitivity: "base" });
  const sorted = [...titles].sort((a, b) => names.compare(a.name, b.name));
  const target = titles.find((x) => x.id === to) ?? (to === title.id ? title : null);
  // A new one gets an episode's number or is a film.
  const numbered = !extra && (target === null || target.kind === "series");
  const [s, e, y] = [readCount(season), readCount(episode), readYear(year)];
  const filled = (target !== null || (name.trim() !== "" && y !== undefined)) && (!numbered || (s !== undefined && e !== undefined && (e !== null || target === null)));

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || !filled) return;
    setBusy(true);
    const done = await correct(() =>
      ipc.media.placeFile(file.fileId, {
        to: target === null ? { kind: "new", name: name.trim(), year: y ?? null, title: numbered && e != null ? "series" : "film" } : { kind: "title", id: target.id },
        season: numbered && e != null ? (s ?? null) : null,
        episode: numbered ? (e ?? null) : null,
        extra,
        alike: alike && to !== title.id,
      }),
    );
    setBusy(false);
    if (done) onClose();
  };

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent title={p.title} description={<span className="break-all">{file.fileName}</span>}>
        <form onSubmit={(event) => void save(event)} className="flex min-h-0 flex-1 flex-col">
          <DialogBody className="flex flex-col gap-5">
            <div className="grid grid-cols-[minmax(0,1fr)_88px_88px] gap-3">
              <Field id="place-to" label={p.to}>
                <Select id="place-to" value={to} onValueChange={setTo} options={[...sorted.map((x) => ({ value: x.id, label: x.year === null ? x.name : `${x.name} (${x.year})` })), { value: NEW, label: p.fresh }]} />
              </Field>
              <Field id="place-season" label={p.season}>
                <Input id="place-season" className="numeric" inputMode="numeric" maxLength={4} value={season} disabled={!numbered} aria-invalid={s === undefined} onChange={(x) => setSeason(x.target.value)} />
              </Field>
              <Field id="place-episode" label={p.episode}>
                <Input id="place-episode" className="numeric" inputMode="numeric" maxLength={4} value={episode} disabled={!numbered} aria-invalid={e === undefined} autoFocus onChange={(x) => setEpisode(x.target.value)} />
              </Field>
            </div>
            {to === NEW ? (
              <div className="grid grid-cols-[minmax(0,1fr)_112px] gap-3">
                <Field id="place-name" label={p.name}>
                  <Input id="place-name" value={name} onChange={(x) => setName(x.target.value)} />
                </Field>
                <Field id="place-year" label={t.media.fix.year} error={y === undefined ? t.media.fix.yearBad : null}>
                  <Input id="place-year" className="numeric" inputMode="numeric" maxLength={4} value={year} aria-invalid={y === undefined} onChange={(x) => setYear(x.target.value)} />
                </Field>
              </div>
            ) : null}
            <ToggleRow title={p.extra} hint={p.extraHint} checked={extra} disabled={false} onChange={setExtra} />
            <ToggleRow title={p.alike} hint={p.alikeHint} checked={alike && to !== title.id} disabled={to === title.id} onChange={setAlike} />
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button onClick={onClose} disabled={busy}>
              {t.common.cancel}
            </Button>
            <Button type="submit" variant="primary" disabled={busy || !filled}>
              {t.common.save}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
