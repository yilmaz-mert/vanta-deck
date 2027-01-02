import { ArrowDownToLine } from "lucide-react";
import type { ReactNode } from "react";
import { changePlayer, setUpPlayer, usePlayer } from "@/app/player";
import { BusyButton } from "@/components/ui/busy-button";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Segmented } from "@/components/ui/segmented";
import { Select } from "@/components/ui/select";
import { StatusDot, type StatusTone } from "@/components/ui/status-dot";
import { ToggleRow } from "@/components/ui/toggle-row";
import { getLocale, intlTag, LOCALE_NAMES, useT } from "@/i18n";
import type { PlayerState } from "@/lib/tauri";
import { EmakiMark } from "./EmakiMark";
import { firstOptions, languageOptions, picksLanguage, type SetupState, secondOptions, setupState, withFirst, withSecond } from "./player-view";
import { SetupLine } from "./SetupLine";

/** Settings → Oynatıcı: the program itself, and how films open in it. */
export function PlayerSection() {
  const state = usePlayer((s) => s.state);
  return (
    <>
      <Program state={state} />
      {state === null ? null : <Choices settings={state.settings} />}
    </>
  );
}

const TONE: Record<SetupState, StatusTone> = { ready: "ok", setup: "idle", missing: "idle", unavailable: "idle", failed: "warn" };

function Program({ state }: { state: PlayerState | null }) {
  const m = useT();
  const s = m.player.settings;
  const installing = usePlayer((p) => p.installing);
  const now = state === null ? null : setupState(state);
  const offers = now === "missing" || now === "failed" || now === "setup";
  return (
    <Panel data-setting="player">
      <PanelHeader
        title={s.title}
        aside={
          now === null ? null : (
            <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
              <StatusDot tone={TONE[now]} />
              {now === "ready" && state?.version ? `${s.state.ready} · ${s.version(state.version)}` : s.state[now]}
            </span>
          )
        }
      />
      <div className="flex flex-col gap-4 px-5 pt-1 pb-5">
        <div className="flex items-center gap-4">
          <EmakiMark />
          <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{s.about}</p>
        </div>
        {now === "unavailable" ? <p className="max-w-[68ch] text-[12px] leading-relaxed text-muted-foreground">{s.unavailable}</p> : null}
        {offers ? (
          <>
            <SetupLine>
              <p className="text-[12px] leading-relaxed text-muted-foreground">{s.missing}</p>
            </SetupLine>
            <div>
              <BusyButton busy={installing || now === "setup"} disabled={installing || now === "setup"} icon={<ArrowDownToLine />} onClick={() => void setUpPlayer()}>
                {now === "failed" ? m.common.retry : m.player.setup.startOnly}
              </BusyButton>
            </div>
          </>
        ) : null}
      </div>
    </Panel>
  );
}

function Choices({ settings }: { settings: PlayerState["settings"] }) {
  const m = useT();
  const s = m.player.settings;
  return (
    <Panel>
      <PanelHeader title={s.languages} />
      <div className="flex flex-col gap-4 px-5 pt-1 pb-5">
        <p className="max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{s.languagesHint}</p>
        <Languages id="player-audio" title={s.audio} hint={s.audioHint} chosen={settings.audio} off={false} onChange={(audio) => void changePlayer({ audio })} />
        <Languages id="player-subtitles" title={s.subtitles} hint={s.subtitlesHint} chosen={settings.subtitles} off onChange={(subtitles) => void changePlayer({ subtitles })} />
        <Row id="player-hdr" title={s.hdr} hint={s.hdrHint}>
          <Segmented label={s.hdr} options={s.hdrModes} value={settings.hdr} onChange={(hdr) => void changePlayer({ hdr })} />
        </Row>
        <div data-setting="player-media-controls" className="border-t border-hairline pt-4">
          <ToggleRow title={s.mediaControls} hint={s.mediaControlsHint} checked={settings.mediaControls} disabled={false} onChange={(mediaControls) => void changePlayer({ mediaControls })} />
        </div>
      </div>
    </Panel>
  );
}

function Languages({ id, title, hint, chosen, off, onChange }: { id: string; title: string; hint: string; chosen: readonly string[]; off: boolean; onChange: (languages: string[]) => void }) {
  const m = useT();
  const s = m.player.settings;
  const languages = languageOptions(intlTag());
  const app = LOCALE_NAMES[getLocale()];
  return (
    <Row id={id} title={title} hint={hint}>
      <div className="flex shrink-0 flex-col gap-2 @[620px]:flex-row">
        <Select aria-label={`${title}: ${s.first}`} className="w-[210px]" value={chosen[0] ?? ""} options={firstOptions(languages, app, off, m)} onValueChange={(first) => onChange(withFirst(chosen, first))} />
        <Select
          aria-label={`${title}: ${s.second}`}
          className="w-[210px]"
          value={chosen[1] ?? ""}
          disabled={!picksLanguage(chosen)}
          options={secondOptions(languages, app, chosen, m)}
          onValueChange={(second) => onChange(withSecond(chosen, second))}
        />
      </div>
    </Row>
  );
}

function Row({ id, title, hint, children }: { id: string; title: string; hint: string; children: ReactNode }) {
  return (
    <div data-setting={id} className="flex items-center gap-6 border-t border-hairline pt-4">
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium text-foreground">{title}</p>
        <p className="mt-0.5 max-w-[68ch] text-[12px] leading-relaxed text-muted-foreground">{hint}</p>
      </div>
      {children}
    </div>
  );
}
