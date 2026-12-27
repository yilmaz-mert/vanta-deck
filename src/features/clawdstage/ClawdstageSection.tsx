import { ArrowDownToLine, Check, Download, Eraser, Pause, Play, RotateCw, Trash2 } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { BusyButton } from "@/components/ui/busy-button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { ToggleRow } from "@/components/ui/toggle-row";
import { useClawdstageUpdate } from "@/app/clawdstage-update";
import { useStartWithWindows } from "@/app/start-with-windows";
import { useT } from "@/i18n";
import { describeError } from "@/lib/error-text";
import { plainSize } from "@/lib/format";
import { type ClawdstageProblem, type ClawdstageState, ipc } from "@/lib/tauri";
import { ButtonsPanel } from "./ButtonsPanel";
import { CardPanel, ProjectsPanel } from "./CardPanels";
import { CardDelivery, CardPreview } from "./CardPreview";
import { cleanHooks, install, lookForUpdate, pause, setPauseInGames, turnOff, turnOnOrAsk, update, useClawdstage, useFreshClawdstage } from "./clawdstage-store";
import { statusOf, updateOf } from "./clawdstage-view";
import { ConnectionPanel } from "./ConnectionPanel";
import { Disclosure } from "./Disclosure";
import { ConsentDialog, RemoveDialog } from "./dialogs";

/**
 * ClawdStage in Settings → Dev Mode: everything about it, for it has no page.
 * Not installed it is a few lines and one button; nothing runs before that.
 */
export function ClawdstageSection() {
  useFreshClawdstage();
  const m = useT();
  const t = m.clawdstage;
  const state = useClawdstage((s) => s.state);
  const loadError = useClawdstage((s) => s.loadError);
  if (state === null) {
    return (
      <Panel data-setting="clawdstage">
        <PanelHeader title={t.title} />
        <p role={loadError === null ? "status" : "alert"} className="px-5 pt-1 pb-5 text-[13px] leading-relaxed text-muted-foreground">
          {loadError ?? "…"}
        </p>
      </Panel>
    );
  }
  if (!state.installed) return <Setup state={state} />;
  return (
    <>
      <MainPanel state={state} />
      <CardPanel state={state} />
      <ButtonsPanel state={state} />
      <ProjectsPanel state={state} />
      <ConnectionPanel state={state} />
      <WhenPanel state={state} />
      <RemoveRow />
      <ConsentDialog />
      <RemoveDialog />
    </>
  );
}

function Status({ state }: { state: ClawdstageState }) {
  const t = useT().clawdstage;
  const { status, tone } = statusOf(state);
  return (
    <span role="status" className="flex items-center gap-2.5 text-[13px] text-muted-foreground">
      <StatusDot tone={tone} />
      {t.status[status]}
    </span>
  );
}

/** As high as the header leaves room for: nothing moves when it comes or goes. */
function Update({ state }: { state: ClawdstageState }) {
  const t = useT().clawdstage.update;
  const busy = useClawdstage((s) => s.busy);
  const pressed = useClawdstageUpdate((s) => s.running);
  const on = state.enabled && state.agreed;
  useEffect(() => {
    if (on) void lookForUpdate();
  }, [on]);
  const offered = state.update?.needsApp === false ? state.update.version : null;
  useEffect(() => {
    // Seen here: no notice about it later.
    if (offered !== null) ipc.clawdstage.updateNotice().catch((e: unknown) => console.error("clawdstage: the update stays unread", e));
  }, [offered]);
  const newer = updateOf(state, pressed);
  if (newer === null) return null;
  if (newer.doing === "needsApp") return <span className="text-[12px] text-faint">{t.needsApp}</span>;
  const running = newer.doing === "running";
  return (
    <BusyButton busy={running} icon={<ArrowDownToLine aria-hidden />} size="sm" className="h-7 px-2.5 text-[12px]" disabled={running || busy !== null} onClick={() => void update()}>
      {t.action(newer.version)}
    </BusyButton>
  );
}

function Setup({ state }: { state: ClawdstageState }) {
  const t = useT().clawdstage;
  const busy = useClawdstage((s) => s.busy);
  // Also one that Rust began: its files were gone when Vanta Deck started.
  const installing = busy === "install" || state.phase === "installing";
  return (
    <Panel data-setting="clawdstage">
      <PanelHeader title={t.title} />
      <div className="px-5 pt-1 pb-5">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-foreground">{t.setup.summary}</p>
        <ul className="mt-4 flex flex-col gap-2.5">
          {t.setup.points.map((point) => (
            <li key={point} className="flex max-w-[72ch] gap-2.5 text-[13px] leading-relaxed text-muted-foreground">
              <Check className="mt-[3px] size-4 shrink-0 text-faint" strokeWidth={1.75} aria-hidden />
              {point}
            </li>
          ))}
        </ul>
        {state.problem === null && !state.hooksMayRemain ? null : (
          <div className="mt-5 flex flex-col gap-4 border-t border-hairline pt-4">
            {state.problem === null ? null : <Problem problem={state.problem} retry={false} />}
            {state.hooksMayRemain ? <HooksRemain /> : null}
          </div>
        )}
        <div className="mt-5 flex flex-wrap items-center gap-x-4 gap-y-2.5 border-t border-hairline pt-4">
          <BusyButton busy={installing} icon={<Download aria-hidden />} variant="primary" disabled={busy !== null || installing} onClick={() => void install()}>
            {t.setup.install}
          </BusyButton>
          <p className="max-w-[52ch] text-[12px] leading-relaxed text-faint">{t.setup.note(state.version, plainSize(state.downloadBytes))}</p>
        </div>
      </div>
    </Panel>
  );
}

function MainPanel({ state }: { state: ClawdstageState }) {
  const t = useT().clawdstage;
  const busy = useClawdstage((s) => s.busy);
  const at = useClawdstage((s) => s.at);
  const wanted = useClawdstage((s) => s.wanted);
  return (
    <Panel data-setting="clawdstage">
      <PanelHeader
        title={t.title}
        aside={
          <div className="flex items-center gap-4">
            <Update state={state} />
            <Status state={state} />
          </div>
        }
      />
      <div className="flex flex-col gap-4 px-5 pt-2 pb-5">
        <ToggleRow title={t.toggle} hint={t.toggleHint} checked={wanted ?? state.enabled} disabled={busy !== null && wanted !== true} onChange={(on) => (on ? turnOnOrAsk() : void turnOff())} />
        {state.problem === null ? null : <Problem problem={state.problem} retry={state.phase === "failed" && state.enabled} />}
        {state.hooksMayRemain ? <HooksRemain /> : null}
        <div className="flex gap-4 border-t border-hairline pt-4">
          <CardPreview state={state} now={at} />
          <div className="flex w-[190px] shrink-0 flex-col items-end gap-2">
            <BusyButton
              busy={busy === "pause"}
              icon={state.pausedByUser ? <Play aria-hidden /> : <Pause aria-hidden />}
              size="sm"
              disabled={state.live === null || busy !== null}
              onClick={() => void pause(!state.pausedByUser)}
            >
              {state.pausedByUser ? t.resume : t.pause}
            </BusyButton>
            <CardDelivery state={state} />
          </div>
        </div>
      </div>
    </Panel>
  );
}

/** Why it does not run or answer, and what to do; its own last words only on request. */
function Problem({ problem, retry }: { problem: ClawdstageProblem; retry: boolean }) {
  const m = useT();
  const t = m.clawdstage;
  const busy = useClawdstage((s) => s.busy);
  return (
    <div className="flex items-start gap-4">
      <div role="alert" className="min-w-0 flex-1 text-[13px] leading-relaxed">
        <p className="max-w-[76ch] text-destructive select-text">{describeError(problem.message, problem, m)}</p>
        {problem.detail ? (
          <Disclosure label={t.detail} className="mt-1 text-[12px] text-muted-foreground">
            <p className="mt-1 max-w-[76ch] pl-[18px] break-words select-text">{problem.detail}</p>
          </Disclosure>
        ) : null}
      </div>
      {retry ? (
        <BusyButton busy={busy === "switch"} icon={<RotateCw aria-hidden />} size="sm" disabled={busy !== null} onClick={turnOnOrAsk}>
          {m.common.retry}
        </BusyButton>
      ) : null}
    </div>
  );
}

function HooksRemain() {
  const t = useT().clawdstage;
  const busy = useClawdstage((s) => s.busy);
  return (
    <div className="flex items-start gap-4">
      <p className="flex min-w-0 max-w-[76ch] flex-1 gap-2.5 text-[13px] leading-relaxed text-foreground">
        <StatusDot tone="warn" className="mt-[7px]" />
        {t.hooksRemain}
      </p>
      <BusyButton busy={busy === "clean"} icon={<Eraser aria-hidden />} size="sm" disabled={busy !== null} onClick={() => void cleanHooks()}>
        {t.cleanHooks}
      </BusyButton>
    </div>
  );
}

/** When it runs: with Vanta Deck, which has to start with Windows for that, and not into a game. */
function WhenPanel({ state }: { state: ClawdstageState }) {
  const m = useT();
  const t = m.clawdstage.when;
  const windows = useStartWithWindows();
  return (
    <Panel data-setting="clawdstage-when">
      <PanelHeader title={t.title} />
      <div className="flex flex-col gap-4 px-5 pt-2 pb-5">
        <ToggleRow title={t.games} hint={t.gamesHint} checked={state.pauseInGames} disabled={false} onChange={(on) => void setPauseInGames(on)} />
        <Divided>
          <ToggleRow
            title={m.settings.startup.label}
            hint={windows.state === "elsewhere" ? m.settings.startup.elsewhere : t.windowsHint}
            checked={windows.state === "on"}
            pending={windows.state === null}
            disabled={windows.busy}
            onChange={(on) => void windows.change(on)}
          />
        </Divided>
      </div>
    </Panel>
  );
}

function Divided({ children }: { children: ReactNode }) {
  return <div className="border-t border-hairline pt-4">{children}</div>;
}

function RemoveRow() {
  const t = useT().clawdstage;
  const busy = useClawdstage((s) => s.busy);
  const ask = useClawdstage((s) => s.ask);
  const version = useClawdstage((s) => s.state?.version ?? "");
  return (
    <div data-setting="clawdstage-remove" className="flex items-center gap-4 px-1">
      <p className="min-w-0 flex-1 text-[12px] text-faint">{t.version(version)}</p>
      <BusyButton busy={busy === "remove"} icon={<Trash2 aria-hidden />} size="sm" variant="ghost" className="text-destructive" disabled={busy !== null} onClick={() => ask("remove")}>
        {t.remove.open}
      </BusyButton>
    </div>
  );
}
