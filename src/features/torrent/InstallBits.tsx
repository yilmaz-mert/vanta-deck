/** The small parts the views of the install window share. */
import { ChevronDown, FileCheck, type LucideIcon, ShieldCheck } from "lucide-react";
import { type ReactNode, useId, useRef, useState } from "react";
import { notify } from "@/app/notices";
import { formatSize, useTorrents } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Figure } from "@/components/ui/figure";
import { getT, useT } from "@/i18n";
import { formatPercent } from "@/lib/format";
import { revealSoon } from "@/lib/reveal";
import { errorMessage, type VerifyReport } from "@/lib/tauri";
import { cn } from "@/lib/utils";

/** What has no frame starts and ends where the words in the frame above do. */
export const INSET = "px-[17px]";
/** The scrollbar's room is part of the side padding: when "Diğer seçenekler" makes the body scroll, nothing moves sideways. */
export const STEADY = "pr-[14px] [scrollbar-gutter:stable]";

/** An icon column as wide as a checkbox, the words, and at most one control. */
export function Line({ icon: Icon, title, hint, children }: { icon: LucideIcon; title: string; hint?: ReactNode; children?: ReactNode }) {
  return (
    <div className="flex items-center gap-3">
      <Icon className={cn("size-4 shrink-0 text-muted-foreground", hint !== undefined && "mt-0.5 self-start")} aria-hidden />
      <div className="min-w-0 flex-1">
        <p className="text-[13px] leading-relaxed text-foreground">{title}</p>
        {hint !== undefined ? <div className="text-[12px] leading-relaxed text-muted-foreground tabular-nums">{hint}</div> : null}
      </div>
      {children}
    </div>
  );
}

export function Box({ checked, onChange, label, hint, size, disabled = false }: { checked: boolean; onChange: (on: boolean) => void; label: string; hint?: string | undefined; size?: string; disabled?: boolean }) {
  return (
    <label className={cn("flex items-start gap-3 text-[13px] leading-relaxed", disabled ? "cursor-not-allowed text-muted-foreground" : "cursor-pointer text-foreground")}>
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} className="mt-0.5 size-4 shrink-0 accent-brand-control" />
      <span className="min-w-0 flex-1">
        {label}
        {hint !== undefined ? <span className="block text-[12px] text-muted-foreground">{hint}</span> : null}
      </span>
      {size !== undefined ? <span className="numeric mt-px shrink-0 text-[12px] leading-relaxed text-muted-foreground"><Figure>{size}</Figure></span> : null}
    </label>
  );
}

/** The same two remembered boxes as "Bitince kur" has. Nothing checks what the game's own setup installed: its download stays. */
export function AfterBoxes({ setupBytes }: { /** `null`: no box for them. */ setupBytes: number | null }) {
  const t = useT().torrent;
  const prefs = useUiStore((s) => s.prefs.autoInstall);
  const setPrefs = useUiStore((s) => s.setAutoInstall);
  return (
    <div className="space-y-3.5">
      {setupBytes !== null ? (
        <Box checked={prefs.wipeSetup} onChange={(wipeSetup) => setPrefs({ wipeSetup })} label={t.install.setup.wipe} hint={t.install.setup.wipeHint} size={formatSize(setupBytes)} />
      ) : null}
      <Box checked={prefs.shortcut} onChange={(shortcut) => setPrefs({ shortcut })} label={t.auto.shortcut} hint={t.auto.shortcutHint} />
    </div>
  );
}

/** A quiet button that opens more below itself. */
export function Disclosure({ label, className, children }: { label: string; className?: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const panel = useId();
  const shown = useRef<HTMLDivElement>(null);
  return (
    <div className={className}>
      <button
        type="button"
        aria-expanded={open}
        aria-controls={open ? panel : undefined}
        onClick={() => {
          if (!open) revealSoon(shown);
          setOpen(!open);
        }}
        className="-mx-2 flex h-8 items-center gap-3 rounded-lg px-2 text-[13px] text-muted-foreground outline-none transition-colors duration-150 hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring aria-expanded:text-foreground"
      >
        <ChevronDown className={cn("size-4 transition-transform duration-150", open && "rotate-180")} aria-hidden />
        {label}
      </button>
      {open ? (
        <div id={panel} ref={shown} className="reveal-in pt-2">
          {children}
        </div>
      ) : null}
    </div>
  );
}

/** One thing left to know, and the one button for it. With `ask`, the first press asks; "Vazgeç" then stands where it was. */
export function Extra({
  icon: Icon,
  text,
  hint,
  action,
  actionIcon,
  busy = false,
  disabled = false,
  ask,
  onAction,
}: {
  icon: LucideIcon;
  text: string;
  hint?: string;
  action: string;
  actionIcon: ReactNode;
  busy?: boolean;
  /** Something else is at work on the same files. */
  disabled?: boolean;
  ask?: { text: string; yes: string };
  onAction: () => void;
}) {
  const t = useT();
  const [asking, setAsking] = useState(false);
  const asked = ask !== undefined && asking;
  return (
    <div className="mt-5 flex items-center gap-3 border-t border-hairline pt-4">
      <Icon className={cn("size-4 shrink-0 text-muted-foreground", hint !== undefined && "mt-0.5 self-start")} aria-hidden />
      <div className="min-w-0 flex-1 leading-relaxed tabular-nums" role={asked ? "alert" : undefined}>
        <p className="text-[13px] text-foreground">{text}</p>
        {hint !== undefined ? <p className="text-[12px] text-muted-foreground">{asked ? ask.text : hint}</p> : null}
      </div>
      {asked ? (
        <>
          <Button size="sm" variant="danger" onClick={onAction} disabled={busy || disabled}>
            {busy ? <VantaLoader size={14} tone="mono" /> : actionIcon}
            {ask.yes}
          </Button>
          <Button size="sm" variant="ghost" autoFocus onClick={() => setAsking(false)} disabled={busy}>
            {t.common.cancel}
          </Button>
        </>
      ) : (
        <Button size="sm" onClick={() => (ask === undefined ? onAction() : setAsking(true))} disabled={busy || disabled}>
          {busy ? <VantaLoader size={14} tone="mono" /> : actionIcon}
          {action}
        </Button>
      )}
    </div>
  );
}

export const problemsIn = (report: VerifyReport): number => report.corrupt + report.missing + report.rejected;

/** Looks at files without changing any. The answer takes the hint's place. */
export function CheckLine({
  completedId,
  title,
  hint,
  run,
  disabled = false,
  onBusy,
  onBad,
}: {
  completedId: number;
  title: string;
  hint: string;
  run: () => Promise<VerifyReport>;
  disabled?: boolean;
  onBusy?: (busy: boolean) => void;
  /** Some of the files are not whole. */
  onBad?: (report: VerifyReport) => void;
}) {
  const s = useT().torrent.install.setup;
  const [report, setReport] = useState<VerifyReport | null>(null);
  const [busy, setBusy] = useState(false);
  const progress = useTorrents((st) => (busy && st.verify?.completedId === completedId ? st.verify : null));
  const ratio = progress && progress.bytesTotal > 0 ? progress.bytesDone / progress.bytesTotal : 0;
  const bad = report ? problemsIn(report) : 0;
  const check = async () => {
    setBusy(true);
    onBusy?.(true);
    try {
      const answer = await run();
      setReport(answer);
      if (problemsIn(answer) > 0) onBad?.(answer);
    } catch (e) {
      notify({ tone: "error", title: getT().torrent.install.verifyFailed, message: errorMessage(e) });
    } finally {
      setBusy(false);
      onBusy?.(false);
    }
  };
  return (
    <Line
      icon={FileCheck}
      title={title}
      hint={
        // Only the answer is read out, not every percent on the way to it.
        <span role={busy ? undefined : "status"} className={cn(!busy && report !== null && (bad > 0 ? "text-warning" : "text-foreground"))}>
          {busy ? s.checkRunning(formatPercent(ratio)) : report === null ? hint : report.noManifest ? s.checkUnread : bad > 0 ? s.checkBad(bad) : s.checkOk}
        </span>
      }
    >
      <Button size="sm" className="min-w-32" onClick={() => void check()} disabled={busy || disabled}>
        {busy ? <VantaLoader size={16} value={ratio} /> : <ShieldCheck />}
        {s.checkRun}
      </Button>
    </Line>
  );
}
