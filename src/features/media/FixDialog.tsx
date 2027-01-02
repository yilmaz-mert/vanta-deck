import { type FormEvent, useState } from "react";
import { correct, useMedia } from "@/app/media";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Field, Input } from "@/components/ui/input";
import { Segmented } from "@/components/ui/segmented";
import { Select } from "@/components/ui/select";
import { ToggleRow } from "@/components/ui/toggle-row";
import { collator, useT } from "@/i18n";
import { ipc, type TitleCard, type TitleKind } from "@/lib/tauri";
import { readYear } from "./media-view";

/** What the files' names got wrong, set right by the user. */
export function FixDialog({ card, onClose }: { card: TitleCard; onClose: () => void }) {
  const t = useT();
  const f = t.media.fix;
  const titles = useMedia((s) => s.titles) ?? [];
  const [name, setName] = useState(card.name);
  const [year, setYear] = useState(card.year === null ? "" : String(card.year));
  const [kind, setKind] = useState<TitleKind>(card.kind);
  /** `null`: as it was. Then the folder its files lie in goes on saying it. */
  const [anime, setAnime] = useState<boolean | null>(null);
  const [into, setInto] = useState("");
  const [busy, setBusy] = useState(false);
  const read = readYear(year);
  const merging = into !== "";
  const names = collator({ numeric: true, sensitivity: "base" });
  const others = titles.filter((x) => x.id !== card.id && x.kind === kind).sort((a, b) => names.compare(a.name, b.name));

  // Only what is of one kind can be one title: another kind is said first.
  const merge = async () => {
    const id = kind === card.kind ? card.id : await ipc.media.rename(card.id, { name: card.name, year: card.year, kind, anime: null });
    return id === into ? id : ipc.media.merge(id, into);
  };

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (busy || (!merging && (name.trim() === "" || read === undefined))) return;
    setBusy(true);
    const done = await correct(() => (merging ? merge() : ipc.media.rename(card.id, { name: name.trim(), year: read ?? null, kind, anime })));
    setBusy(false);
    if (done) onClose();
  };

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent title={f.title} description={f.hint}>
        <form onSubmit={(e) => void save(e)} className="flex min-h-0 flex-1 flex-col">
          <DialogBody className="flex flex-col gap-5">
            <div className="grid grid-cols-[minmax(0,1fr)_112px] gap-3">
              <Field id="media-name" label={f.name}>
                <Input id="media-name" value={name} disabled={merging} autoFocus onChange={(e) => setName(e.target.value)} />
              </Field>
              <Field id="media-year" label={f.year} error={read === undefined ? f.yearBad : null}>
                <Input id="media-year" className="numeric" inputMode="numeric" maxLength={4} value={year} disabled={merging} aria-invalid={read === undefined} onChange={(e) => setYear(e.target.value)} />
              </Field>
            </div>
            <div className="flex items-center justify-between gap-4">
              <span className="text-[13px] font-medium text-foreground">{f.kind}</span>
              <Segmented label={f.kind} options={f.kinds} value={kind} onChange={(k) => (setKind(k), setInto(""))} />
            </div>
            <ToggleRow title={f.anime} hint={f.animeHint} checked={anime ?? card.anime} disabled={merging} onChange={(on) => setAnime(on === card.anime ? null : on)} />
            {others.length === 0 ? null : (
              <Field id="media-into" label={f.merge} hint={f.mergeHint} className="border-t border-hairline pt-5">
                <Select id="media-into" value={into} onValueChange={setInto} options={[{ value: "", label: f.apart }, ...others.map((x) => ({ value: x.id, label: x.year === null ? x.name : `${x.name} (${x.year})` }))]} />
              </Field>
            )}
          </DialogBody>
          <DialogFooter className="justify-end">
            <Button onClick={onClose} disabled={busy}>
              {t.common.cancel}
            </Button>
            <Button type="submit" variant="primary" disabled={busy || (!merging && (name.trim() === "" || read === undefined))}>
              {t.common.save}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
