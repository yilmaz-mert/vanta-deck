import { Check } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { type ExtrasDraft, NO_DRAFT, readDraft } from "@/app/extras-draft";
import { editDraft, saveDraft, saveNote, useExtrasDrafts } from "@/app/extras-drafts";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Field, fieldControl, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { formatCount, getT, useT } from "@/i18n";
import { isPackaged, startsThroughStore, STORE_NAME } from "@/lib/stores";
import { errorMessage, type Game, IpcCallError } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { MAX_LAUNCH_ARGS_CHARS, MAX_NOTES_CHARS } from "./game-extras";

/**
 * The arguments the game starts with, and the user's own notes on it. The
 * notes save themselves when they are left; the arguments wait for the button.
 */
export function LaunchNotesPanel({ game }: { game: Game }) {
  const common = useT().common;
  const t = useT().library.launch;
  const draft = useExtrasDrafts((s) => s.drafts[game.id]) ?? NO_DRAFT;
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [argsError, setArgsError] = useState<string | null>(null);
  const { launchArgs, notes, dirty } = readDraft(draft, game);
  const gameId = game.id;
  // An Xbox game starts only through Windows: it takes no arguments at all.
  const packaged = isPackaged(game);
  const viaStore = game.store !== null && startsThroughStore(game) ? STORE_NAME[game.store] : null;

  const edit = (change: Partial<ExtrasDraft>) => {
    setSaved(false);
    if (change.launchArgs !== undefined) setArgsError(null);
    editDraft(gameId, change);
  };

  // A page that goes away sends no blur.
  useEffect(() => () => void saveNote(gameId), [gameId]);

  // `saving` stays out of it: it would disable the button this very click is on.
  const leaveNotes = async () => {
    if (await saveNote(gameId)) setSaved(true);
  };

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (!dirty || saving) return;
    setSaving(true);
    try {
      await saveDraft(gameId);
      setArgsError(null);
      setSaved(true);
    } catch (e) {
      // A refused argument is shown at its field, anything else as a notice.
      if (e instanceof IpcCallError && e.coded?.code.startsWith("launchArgs.")) setArgsError(errorMessage(e));
      else notify({ tone: "error", title: getT().library.launch.saveFailed, message: errorMessage(e) });
    } finally {
      setSaving(false);
    }
  };

  return (
    <Panel className="col-span-12">
      <PanelHeader title={t.title} />
      <form onSubmit={(event) => void save(event)} className="flex flex-col gap-4 px-5 pt-3 pb-5">
        {packaged ? null : (
          <Field id="launch-args" label={t.args} hint={viaStore ? t.argsStore(viaStore) : t.argsHint} error={argsError}>
            <Input
              id="launch-args"
              value={launchArgs}
              onChange={(event) => edit({ launchArgs: event.target.value })}
              placeholder="-dx11 -windowed"
              className="numeric text-[12px]"
              maxLength={MAX_LAUNCH_ARGS_CHARS}
              spellCheck={false}
              autoComplete="off"
              aria-invalid={argsError !== null}
              aria-describedby={argsError ? "launch-args-error" : "launch-args-hint"}
            />
          </Field>
        )}
        <Field id="game-notes" label={t.notes}>
          <textarea
            id="game-notes"
            value={notes}
            onChange={(event) => edit({ notes: event.target.value })}
            onBlur={() => void leaveNotes()}
            placeholder={t.notesPlaceholder}
            rows={4}
            maxLength={MAX_NOTES_CHARS}
            className={cn(fieldControl, "h-auto min-h-[96px] resize-y py-2 leading-relaxed select-text")}
          />
        </Field>
        <div className="flex min-h-9 items-center gap-3">
          <Button type="submit" variant="primary" disabled={!dirty || saving}>
            {saving ? <VantaLoader tone="mono" /> : null}
            {common.save}
          </Button>
          <p role="status" className="flex items-center gap-1.5 text-[12px] text-muted-foreground">
            {!saving && dirty ? t.unsaved : null}
            {!saving && !dirty && saved ? (
              <>
                <Check className="size-3.5 text-foreground" aria-hidden />
                {t.saved}
              </>
            ) : null}
          </p>
          {notes.length > MAX_NOTES_CHARS * 0.9 ? (
            <p className="numeric ml-auto text-[12px] text-faint">
              {formatCount(notes.length)} / {formatCount(MAX_NOTES_CHARS)}
            </p>
          ) : null}
        </div>
      </form>
    </Panel>
  );
}
