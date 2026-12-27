import { useEffect, useRef, useState } from "react";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { ToggleRow } from "@/components/ui/toggle-row";
import { useT } from "@/i18n";
import { cn } from "@/lib/utils";
import type { ClawdstageCardChanges, ClawdstageCardSettings, ClawdstageState } from "@/lib/tauri";
import { changeCard, useClawdstage } from "./clawdstage-store";
import { namedButton, type OwnButton, ownButtonChange, projectPageOf } from "./clawdstage-view";

/** The links under the card, in the order Discord gets them. Like the rest of the card they are ClawdStage's own settings. */
export function ButtonsPanel({ state }: { state: ClawdstageState }) {
  const m = useT().clawdstage;
  const t = m.buttons;
  const card = useClawdstage((s) => s.live?.cardSettings ?? null);
  const disabled = state.live === null;
  const page = card === null ? null : projectPageOf(card, state.live);
  return (
    <Panel data-setting="clawdstage-buttons">
      <PanelHeader title={t.title} />
      <div className="flex flex-col gap-4 px-5 pt-1 pb-5">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{state.phase === "running" ? t.hint : m.card.whileOff}</p>
        {card === null ? null : (
          <>
            <ToggleRow title={t.ours} hint={t.oursHint} checked={card.clawdstageButton} disabled={disabled} onChange={(on) => void changeCard({ clawdstageButton: on })} />
            <div className="border-t border-hairline pt-4">
              <ToggleRow title={t.project} hint={t.projectHint} checked={card.projectButton} disabled={disabled} onChange={(on) => void changeCard({ projectButton: on })} />
              {page === null ? null : (
                <p role="status" className="mt-1.5 pr-[52px] text-[12px] leading-[18px] text-foreground">
                  {t.page[page]}
                </p>
              )}
            </div>
            <Own card={card} disabled={disabled} />
          </>
        )}
      </div>
    </Panel>
  );
}

/** One after the other: switched off right after a text was left, "off" has to arrive last. */
let turn: Promise<unknown> = Promise.resolve();
/** How many ClawdStage has not answered: what it said last is out of date until then. */
let waiting = 0;
function changeInTurn(changes: ClawdstageCardChanges): Promise<boolean> {
  waiting++;
  const done = turn.then(() => changeCard(changes)).finally(() => waiting--);
  turn = done;
  return done;
}

/**
 * The user's own button. Saved like the application id: when a field is left,
 * with Enter, and when Settings closes. Switched on without an address it only
 * opens its fields; ClawdStage hears of it once there is one.
 */
function Own({ card, disabled }: { card: ClawdstageCardSettings; disabled: boolean }) {
  const t = useT().clawdstage.buttons;
  const saved: OwnButton = { label: card.customButtonLabel ?? "", url: card.customButtonUrl ?? "" };
  // What was typed and is not saved. While there is none the fields show what
  // ClawdStage says, so its answer every second never overwrites a text.
  const [typed, setTyped] = useState<OwnButton | null>(null);
  const [said, setSaid] = useState<keyof typeof t.said | null>(null);
  // Where the switch was put, as long as ClawdStage does not say the same: until
  // it has answered, and while it waits for an address.
  const [put, setPut] = useState<boolean | null>(null);
  // The address the text was last held against; `null`: the saved one.
  const named = useRef<string | null>(null);
  // An answer to what has changed since counts for nothing.
  const edits = useRef(0);
  // The one that is on its way: Enter and then leaving the field do not send it twice.
  const sending = useRef<number | null>(null);
  const startInUrl = useRef(false);
  const urlField = useRef<HTMLInputElement>(null);
  const on = put ?? card.customButton;
  const shown = typed ?? saved;

  const forget = () => {
    edits.current++;
    named.current = null;
    setTyped(null);
    setSaid(null);
  };
  const edit = (part: Partial<OwnButton>) => {
    edits.current++;
    setTyped({ ...shown, ...part });
    // Half typed is not wrong yet, but what was not saved still is not.
    setSaid((before) => (before === null ? null : "unsaved"));
  };
  const save = async (from: OwnButton) => {
    const now = namedButton(from, named.current ?? saved.url);
    named.current = now.url;
    const change = ownButtonChange(now, saved.url);
    const mine = ++edits.current;
    setTyped(now);
    if ("wait" in change) return setSaid(change.wait);
    if (disabled) return setSaid("unsaved");
    setPut(true);
    const { customButton, customButtonLabel, customButtonUrl } = change.send;
    const same = waiting === 0 && customButton === card.customButton && customButtonLabel === saved.label && customButtonUrl === saved.url;
    sending.current = mine;
    const done = same || (await changeInTurn(change.send));
    if (sending.current === mine) sending.current = null;
    if (mine !== edits.current) return;
    if (!done) return setSaid("unsaved");
    // Without an address the switch stays on, waiting for one.
    setPut(customButton ? null : true);
    forget();
  };
  const leave = () => {
    if (typed !== null && sending.current !== edits.current) void save(typed);
  };
  const typing = useRef(false);
  typing.current = typed !== null;
  const atEnd = useRef(leave);
  atEnd.current = leave;
  // Closing Settings with the cursor in a field takes it away without a blur.
  useEffect(() => () => atEnd.current(), []);
  // It went while something was being typed: a field that is switched off is not left.
  useEffect(() => {
    if (disabled && typing.current) setSaid((before) => before ?? "unsaved");
  }, [disabled]);
  const switchOff = async () => {
    forget();
    const mine = edits.current;
    await changeInTurn({ customButton: false });
    if (mine === edits.current) setPut(null);
  };
  const flip = (to: boolean) => {
    setPut(to);
    if (!to) void switchOff();
    else if (shown.url.trim() !== "") void save(shown);
    else startInUrl.current = true;
  };
  // Not before the fields are there, and only after the switch.
  useEffect(() => {
    if (startInUrl.current) urlField.current?.focus();
    startInUrl.current = false;
  }, [on]);

  const field = (part: keyof OwnButton, wrong: boolean) => ({
    id: `clawdstage-own-${part}`,
    autoComplete: "off",
    value: shown[part],
    disabled,
    "aria-invalid": wrong || undefined,
    "aria-describedby": "clawdstage-own-said",
    onChange: (e: { target: { value: string } }) => edit({ [part]: e.target.value }),
    onBlur: leave,
    onKeyDown: (e: { key: string }) => {
      if (e.key === "Enter") leave();
    },
  });
  const wrongUrl = said === "badUrl" || said === "longUrl";
  const wrong = said === "badLabel" || wrongUrl;
  return (
    <div className="border-t border-hairline pt-4">
      <ToggleRow title={t.own} hint={t.ownHint} checked={on} disabled={disabled} onChange={flip} />
      {on ? (
        <div className="mt-3">
          <div className="grid gap-x-4 gap-y-3 @[520px]:grid-cols-[180px_minmax(0,1fr)]">
            <Field id="clawdstage-own-label" label={t.label}>
              <Input {...field("label", said === "badLabel")} maxLength={32} placeholder="My GitHub" />
            </Field>
            <Field id="clawdstage-own-url" label={t.url}>
              <Input ref={urlField} {...field("url", wrongUrl)} inputMode="url" spellCheck={false} placeholder="https://" />
            </Field>
          </div>
          {/* Its line is there from the start: nothing moves when it has something to say. */}
          <p id="clawdstage-own-said" role="status" className={cn("mt-1.5 min-h-[18px] text-[12px] leading-[18px]", wrong ? "text-destructive" : "text-muted-foreground")}>
            {said === null ? null : t.said[said]}
          </p>
        </div>
      ) : null}
    </div>
  );
}
