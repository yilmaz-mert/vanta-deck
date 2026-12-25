import { Eye, EyeOff } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Segmented } from "@/components/ui/segmented";
import { Select } from "@/components/ui/select";
import { ToggleRow } from "@/components/ui/toggle-row";
import { useT } from "@/i18n";
import type { ClawdstageCardSettings, ClawdstageState } from "@/lib/tauri";
import { changeCard, hide, useClawdstage } from "./clawdstage-store";
import { Disclosure } from "./Disclosure";
import { CARD_PARTS, idleChoices, projectRows, reportChoices, validApplicationId } from "./clawdstage-view";

/**
 * What the card shows. These settings are ClawdStage's own and only it can
 * change them: at rest they stand as it left them, and before it has run once
 * there is nothing to show.
 */
export function CardPanel({ state }: { state: ClawdstageState }) {
  const t = useT().clawdstage.card;
  const card = useClawdstage((s) => s.live?.cardSettings ?? null);
  return (
    <Panel data-setting="clawdstage-card">
      <PanelHeader title={t.title} />
      <div className="flex flex-col gap-4 px-5 pt-1 pb-5">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{state.phase === "running" ? t.hint : t.whileOff}</p>
        {card === null ? null : <CardSettings card={card} disabled={state.live === null} />}
      </div>
    </Panel>
  );
}

function CardSettings({ card, disabled }: { card: ClawdstageCardSettings; disabled: boolean }) {
  const m = useT();
  const t = m.clawdstage.card;
  return (
    <>
      <div className="grid gap-x-10 gap-y-4 @[620px]:grid-cols-2">
        {CARD_PARTS.map((part) => (
          <ToggleRow key={part} title={t.parts[part].title} hint={t.parts[part].hint} checked={card[part]} disabled={disabled} onChange={(on) => void changeCard({ [part]: on })} />
        ))}
      </div>
      <Row title={t.type} hint={t.typeHint}>
        <Segmented label={t.type} options={m.clawdstage.activity} value={card.activityType} disabled={disabled} onChange={(activityType) => void changeCard({ activityType })} />
      </Row>
      <Row title={t.report} hint={t.reportHint}>
        <Select
          aria-label={t.report}
          className="w-[120px]"
          value={String(card.reportSeconds)}
          disabled={disabled}
          onValueChange={(secs) => void changeCard({ reportSeconds: Number(secs) })}
          options={reportChoices(card.reportSeconds).map((secs) => ({ value: String(secs), label: m.common.seconds(secs) }))}
        />
      </Row>
      <Row title={t.idle} hint={t.idleHint}>
        <Select
          aria-label={t.idle}
          className="w-[260px]"
          value={String(card.hideIdleMinutes)}
          disabled={disabled}
          onValueChange={(minutes) => void changeCard({ hideIdleMinutes: Number(minutes) })}
          options={idleChoices(card.hideIdleMinutes).map((minutes) => ({ value: String(minutes), label: minutes === 0 ? t.idleOpen : m.common.minutes(minutes) }))}
        />
      </Row>
      <ApplicationId saved={card.discordClientId ?? ""} disabled={disabled} />
    </>
  );
}

function Row({ title, hint, children }: { title: string; hint: string; children: ReactNode }) {
  return (
    <div className="flex items-center gap-6 border-t border-hairline pt-4">
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium text-foreground">{title}</p>
        <p className="mt-0.5 max-w-[68ch] text-[12px] leading-relaxed text-muted-foreground">{hint}</p>
      </div>
      {children}
    </div>
  );
}

/** Saved without a button: when the field is left and with Enter. */
function ApplicationId({ saved, disabled }: { saved: string; disabled: boolean }) {
  const t = useT().clawdstage.card;
  const [text, setText] = useState(saved);
  // Open from the start with an id of one's own; saving one does not open or close it.
  const [open] = useState(saved !== "");
  // Half typed is not wrong yet.
  const [typing, setTyping] = useState(false);
  useEffect(() => setText(saved), [saved]);
  const valid = validApplicationId(text);
  const wrong = !valid && !typing;
  const save = () => {
    setTyping(false);
    if (!disabled && valid && text.trim() !== saved) void changeCard({ discordClientId: text.trim() });
  };
  const leave = useRef(save);
  leave.current = save;
  // Closing Settings with the cursor in the field takes it away without a blur.
  useEffect(() => () => leave.current(), []);
  return (
    <Disclosure label={t.advanced} open={open} className="border-t border-hairline pt-4 text-[13px] font-medium text-foreground">
      <Field id="clawdstage-app" label={t.appId} hint={t.appIdHint} error={wrong ? t.appIdInvalid : null} className="mt-3 min-h-[100px] max-w-[420px] font-normal">
        <Input
          id="clawdstage-app"
          inputMode="numeric"
          spellCheck={false}
          autoComplete="off"
          placeholder={t.appIdOwn}
          value={text}
          disabled={disabled}
          aria-invalid={wrong || undefined}
          aria-describedby={wrong ? "clawdstage-app-error" : "clawdstage-app-hint"}
          onChange={(e) => {
            setTyping(true);
            setText(e.target.value);
          }}
          onBlur={save}
          onKeyDown={(e) => {
            if (e.key === "Enter") save();
          }}
          className="numeric"
        />
      </Field>
    </Disclosure>
  );
}

/** Which projects the card never names, nor shows any card for. */
export function ProjectsPanel({ state }: { state: ClawdstageState }) {
  const t = useT().clawdstage.projects;
  const live = useClawdstage((s) => s.live);
  const busy = useClawdstage((s) => s.busy !== null);
  const [entry, setEntry] = useState("");
  const running = state.live !== null;
  if (live === null) {
    return (
      <Panel data-setting="clawdstage-projects">
        <PanelHeader title={t.title} />
        <p className="max-w-[68ch] px-5 pt-1 pb-5 text-[13px] leading-relaxed text-muted-foreground">{t.whileOff}</p>
      </Panel>
    );
  }
  const rows = projectRows(live);
  const add = async () => {
    if (entry.trim() !== "" && (await hide(entry.trim(), true))) setEntry("");
  };
  return (
    <Panel data-setting="clawdstage-projects">
      <PanelHeader title={t.title} />
      <div className="px-5 pt-1 pb-5">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{t.hint}</p>
        {rows.length === 0 ? <p className="mt-3 text-[13px] text-faint">{live.hooksAgreed ? t.none : t.notConnected}</p> : null}
        <ul className="mt-2">
          {rows.map((row) => {
            const [name, path, action] = row.kind === "seen" ? [row.project.name, row.project.path, t.hide] : [row.entry, t.hidden, t.show];
            return (
              <li key={`${row.kind} ${row.kind === "seen" ? path : name}`} className="flex items-center gap-3 border-b border-hairline py-3">
                <div className="min-w-0 flex-1">
                  <p className="truncate text-[13px] text-foreground select-text" title={name}>
                    {name}
                  </p>
                  <p className="mt-0.5 truncate text-[12px] text-faint" title={path}>
                    {path}
                  </p>
                </div>
                <Button
                  size="sm"
                  disabled={!running || busy}
                  aria-label={`${action}: ${name}`}
                  onClick={() => void hide(row.kind === "seen" ? row.project.path : row.entry, row.kind === "seen")}
                >
                  {row.kind === "seen" ? <EyeOff aria-hidden /> : <Eye aria-hidden />}
                  {action}
                </Button>
              </li>
            );
          })}
        </ul>
        <form
          className="mt-4 flex items-end gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            void add();
          }}
        >
          <Field id="clawdstage-hide" label={t.add} hint={t.addHint} className="max-w-[420px] flex-1">
            <Input id="clawdstage-hide" spellCheck={false} autoComplete="off" value={entry} disabled={!running} onChange={(e) => setEntry(e.target.value)} />
          </Field>
          <Button type="submit" className="mb-[25px]" disabled={!running || busy || entry.trim() === ""}>
            <EyeOff aria-hidden />
            {t.hide}
          </Button>
        </form>
      </div>
    </Panel>
  );
}
