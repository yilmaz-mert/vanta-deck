import { Link2, Unlink } from "lucide-react";
import { BusyButton } from "@/components/ui/busy-button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { useT } from "@/i18n";
import type { ClawdstageState } from "@/lib/tauri";
import { setHooks, useClawdstage } from "./clawdstage-store";
import { connectionOf } from "./clawdstage-view";

/** The hooks in Claude Code's settings: whether the user agreed, whether they are there, and what keeps them from working. */
export function ConnectionPanel({ state }: { state: ClawdstageState }) {
  const t = useT().clawdstage.connection;
  const busy = useClawdstage((s) => s.busy);
  const ask = useClawdstage((s) => s.ask);
  const { live } = state;
  const { said, connected } = connectionOf(state);
  return (
    <Panel data-setting="clawdstage-connection">
      <PanelHeader title={t.title} />
      <div className="flex flex-col gap-3 px-5 pt-1 pb-5">
        <div className="flex items-start gap-6">
          <p className="min-w-0 max-w-[68ch] flex-1 text-[13px] leading-relaxed text-muted-foreground">{t.said[said]}</p>
          {/* At rest it stays in its place: nothing moves when ClawdStage is switched off. */}
          {live === null && !connected ? null : (
            <BusyButton
              busy={busy === "hooks"}
              icon={connected ? <Unlink aria-hidden /> : <Link2 aria-hidden />}
              size="sm"
              disabled={live === null || busy !== null}
              onClick={() => void (connected ? setHooks(false) : ask("connect"))}
            >
              {connected ? t.disconnect : t.connect}
            </BusyButton>
          )}
        </div>
        {(live?.problems ?? []).map((problem) => (
          <p key={problem} className="flex max-w-[76ch] gap-2.5 text-[13px] leading-relaxed text-foreground">
            <StatusDot tone="warn" className="mt-[7px]" />
            {t.problems[problem]}
          </p>
        ))}
      </div>
    </Panel>
  );
}
