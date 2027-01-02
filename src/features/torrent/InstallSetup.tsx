/**
 * Before the install: where, the language and two boxes; the rest is behind
 * "Diğer seçenekler". What Vanta cannot install itself opens the game's own
 * setup window, and this page says what to do there.
 */
import { AppWindow, ArrowRight, FolderInput, Gauge, Languages, MemoryStick, PackageOpen, PackageX, RotateCcw, ShieldCheck } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { formatSize } from "@/app/torrents";
import { useUiStore } from "@/app/ui-store";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { DialogBody, DialogFooter } from "@/components/ui/dialog";
import { Figure } from "@/components/ui/figure";
import { Select } from "@/components/ui/select";
import { getLocale, useT } from "@/i18n";
import { type CompletedDownload, errorMessage, type InstallEngine, type InstallPriority, ipc, type ProbeReport, type SetupInfo, type VerifyReport } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { AfterBoxes, Box, CheckLine, Disclosure, INSET, Line, STEADY } from "./InstallBits";
import { PlaceBox, PlaceMenu, usePlace } from "./InstallPlace";
import {
  buildOptions,
  chooseEngine,
  DEFAULT_PRIORITY,
  extrasOf,
  isMissing,
  isRefused,
  isTight,
  languageName,
  languagesOf,
  leftOut,
  memoryChoices,
  ownOnly,
  type ProbeState,
  startSelection,
  toggleComponent,
} from "./install-options";
import type { Start } from "./install-start";

/** What the last look into a download found, for the page that comes after its files are gone. */
const reports = new Map<number, ProbeReport>();
export const lastReport = (completedId: number): ProbeReport | null => reports.get(completedId) ?? null;

/** What is in the download: read once, for the first folder that can be used; nothing changes. */
function useProbe(item: CompletedDownload, target: string | null): ProbeState {
  const repack = item.kind === "repack";
  const [probe, setProbe] = useState<ProbeState>({ state: repack ? "loading" : "none" });
  const asked = useRef<string | null>(null);
  useEffect(() => {
    if (!repack || target === null || asked.current !== null) return;
    asked.current = target;
    let gone = false;
    let answered = false;
    ipc.torrents.installProbe(item.id, target).then(
      (report) => {
        answered = true;
        reports.set(item.id, report);
        if (!gone) setProbe({ state: "ready", report });
      },
      (e: unknown) => {
        answered = true;
        if (!gone) setProbe({ state: "error", message: errorMessage(e) });
      },
    );
    return () => {
      gone = true;
      // The folder changed before it answered: asked again with the new one.
      if (!answered) asked.current = null;
    };
  }, [item.id, repack, target]);
  return probe;
}

export function SetupView({
  item,
  starting,
  anyway,
  first,
  onStart,
  onBad,
  onClose,
}: {
  item: CompletedDownload;
  starting: boolean;
  /** The download is known to be damaged and the user goes on. */
  anyway: boolean;
  /** The installer chosen at first, when the download has several (`null` = the first of them). */
  first: string | null;
  onStart: (start: Start) => void;
  onBad: (report: VerifyReport) => void;
  onClose: () => void;
}) {
  const t = useT();
  const { setup: s, own: o } = t.torrent.install;
  const locale = getLocale();
  const place = usePlace(item.suggestedName, item.autoInstall?.target ?? item.installed?.folder ?? null);
  const probe = useProbe(item, place.usable ? place.path : null);
  const report = probe.state === "ready" && probe.report.supported ? probe.report : null;

  const [choice, setChoice] = useState<InstallEngine | null>(null);
  const forced = ownOnly(probe);
  const engine = forced ? "wizard" : (choice ?? chooseEngine(probe, item.engineFailed));
  const own = engine === "wizard";
  const [which, setWhich] = useState(() => Math.max(0, item.setups.findIndex((s) => s.relativePath === first)));
  const setup = item.setups[which] ?? item.setups[0];

  const [touched, setTouched] = useState<ReadonlySet<string> | null>(null);
  const selected: ReadonlySet<string> = touched ?? (report ? startSelection(report, locale) : new Set());
  const toggle = (name: string) => report && setTouched(toggleComponent(report, selected, name));
  const languages = report ? languagesOf(report) : [];
  const spoken = languages.find((c) => selected.has(c.name))?.name ?? "";
  const extras = report ? extrasOf(report) : [];
  const without = report ? leftOut(report) : [];

  const [priority, setPriority] = useState<InstallPriority>(DEFAULT_PRIORITY);
  const [memory, setMemory] = useState("auto");
  const [checking, setChecking] = useState(false);

  const free = place.target?.freeBytes ?? null;
  const need = report?.outputBytes ?? null;
  const small = (freeBytes: number | null) => isTight(freeBytes, item.totalBytes, need);
  const tight = probe.state !== "loading" && small(free);
  const refused = tight && report !== null && isRefused(report, selected, free, place.target?.exists === true);
  const room = (() => {
    if (place.target === null) return s.checking;
    const download = formatSize(item.totalBytes);
    if (free === null) return s.roomUnknown(download);
    if (probe.state === "loading") return s.reading(formatSize(free));
    if (need === null) return (tight ? s.tightGuess : s.roomGuess)(download, formatSize(free));
    return (tight ? s.tight : s.room)(formatSize(need), formatSize(free));
  })();
  const ready = place.usable && probe.state !== "loading" && !starting && !checking;

  const start = () => {
    if (place.path === null || !ready) return;
    const limit = memory === "auto" ? { mode: "auto" as const, limitGb: 0 } : { mode: "custom" as const, limitGb: Number(memory) };
    const options = buildOptions(engine, report, selected, limit, priority, useUiStore.getState().prefs.autoInstall);
    onStart({ target: place.path, options: { ...options, setup: setup?.relativePath ?? null } });
  };

  return (
    <>
      <DialogBody className={STEADY}>
        {/* `starting`: Windows is asking; the choices stay as they were pressed. */}
        <div className="space-y-4" inert={starting}>
          {own ? (
            <p className={cn("flex items-start gap-3 text-[13px] leading-relaxed text-foreground", INSET)}>
              <AppWindow className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden />
              {forced ? o.cannot : o.chosen}
            </p>
          ) : null}
          <PlaceBox
            place={place}
            name={item.suggestedName}
            small={small}
            warn={tight}
            line={
              <>
                {room}
                {place.target?.exists ? <span className="block text-muted-foreground">{s.exists}</span> : null}
              </>
            }
          />

          <div className={cn("space-y-4", INSET)}>
            {item.setups.length > 1 ? <SetupChoice setups={item.setups} chosen={which} onChoose={setWhich} /> : null}
            {own ? (
              <>
                <OwnSteps setup={setup} repack={item.kind === "repack"} folder={place.path} />
                <div className="space-y-3.5 border-t border-hairline pt-4">
                  <AfterBoxes setupBytes={null} />
                  {!forced && item.engineFailed && choice === null ? (
                    <Line icon={RotateCcw} title={o.retry} hint={o.retryHint}>
                      <Button size="sm" className="min-w-32" onClick={() => setChoice("arc")}>
                        {o.retryUse}
                        <ArrowRight />
                      </Button>
                    </Line>
                  ) : null}
                </div>
              </>
            ) : (
              <>
                {without.length > 0 ? (
                  <p className="flex items-start gap-3 text-[13px] leading-relaxed text-foreground">
                    <PackageX className="mt-0.5 size-4 shrink-0 text-warning" aria-hidden />
                    {s.leftOut(without.map((c) => c.description || c.name).join(", "))}
                  </p>
                ) : null}
                {languages.length > 0 ? (
                  <Line icon={Languages} title={s.language}>
                    <Select
                      aria-label={s.language}
                      className="w-44 shrink-0"
                      value={spoken}
                      onValueChange={toggle}
                      options={languages.map((c) => ({ value: c.name, label: languageName(c.description || c.name, locale) }))}
                    />
                  </Line>
                ) : null}
                <AfterBoxes setupBytes={item.totalBytes} />
                <Disclosure label={s.more} className="border-t border-hairline pt-3">
                  <div className="space-y-3.5">
                    {extras.length > 0 && report ? (
                      <fieldset className="min-w-0">
                        <legend className="mb-2 text-[13px] font-medium text-foreground">{s.extras}</legend>
                        <div className="space-y-2">
                          {extras.map((c) => {
                            const missing = isMissing(c, report.missingArchives);
                            return (
                              <Box key={c.name} checked={selected.has(c.name)} disabled={missing} onChange={() => toggle(c.name)} label={c.description || c.name} hint={missing ? s.notDownloaded : undefined} />
                            );
                          })}
                        </div>
                      </fieldset>
                    ) : null}
                    <Line icon={Gauge} title={s.speed} hint={s.speedHints[priority]}>
                      <Select
                        aria-label={s.speed}
                        className="w-44 shrink-0"
                        value={priority}
                        onValueChange={(v) => setPriority(v === "full" ? "full" : "balanced")}
                        options={[
                          { value: "balanced", label: s.speeds.balanced },
                          { value: "full", label: s.speeds.full },
                        ]}
                      />
                    </Line>
                    <Line icon={MemoryStick} title={s.memory} hint={s.memoryHint}>
                      <Select
                        aria-label={s.memory}
                        className="w-44 shrink-0"
                        value={memory}
                        onValueChange={setMemory}
                        options={[{ value: "auto", label: s.memoryAuto(report?.memory.autoLimitGb ?? null) }, ...memoryChoices(report?.memory.totalBytes ?? 0).map((gb) => ({ value: String(gb), label: `${gb} GB` }))]}
                      />
                    </Line>
                    {setup?.hasMd5 ? (
                      <CheckLine completedId={item.id} title={s.check} hint={s.checkHint} run={() => ipc.torrents.verifySetup(item.id)} onBusy={setChecking} onBad={onBad} />
                    ) : null}
                    <Line icon={AppWindow} title={s.own} hint={s.ownHint}>
                      <Button size="sm" className="min-w-32" onClick={() => setChoice("wizard")} disabled={checking}>
                        {s.ownUse}
                        <ArrowRight />
                      </Button>
                    </Line>
                  </div>
                </Disclosure>
              </>
            )}
          </div>
        </div>
      </DialogBody>
      <DialogFooter>
        <p role="status" className="mr-auto flex min-w-0 items-center gap-2 text-[12px] leading-snug text-muted-foreground">
          <ShieldCheck className={cn("size-4 shrink-0", starting && "text-foreground")} aria-hidden />
          <span className={cn(starting && "text-foreground")}>{starting ? s.asking : own ? o.maybe : s.once}</span>
        </p>
        {own && choice === "wizard" && !forced ? (
          <Button variant="ghost" onClick={() => setChoice("arc")} disabled={starting}>
            {t.common.back}
          </Button>
        ) : tight && !own && !refused ? (
          <Button variant="ghost" onClick={start} disabled={!ready}>
            {s.anyway}
          </Button>
        ) : (
          <Button variant="ghost" onClick={onClose} disabled={starting}>
            {t.common.cancel}
          </Button>
        )}
        {tight && !own && !starting ? (
          <PlaceMenu place={place} name={item.suggestedName} small={small} label={s.otherDisk} variant="primary" />
        ) : (
          <Button variant="primary" className={cn(starting && "disabled:opacity-100")} onClick={start} disabled={!ready}>
            {starting ? <VantaLoader size={16} tone="mono" /> : own ? <AppWindow /> : <PackageOpen />}
            {own ? o.open : anyway ? s.anyway : s.start}
          </Button>
        )}
      </DialogFooter>
    </>
  );
}

/** Several installers in one download (GOG: the game and its extras): which one runs now. */
function SetupChoice({ setups, chosen, onChoose }: { setups: readonly SetupInfo[]; chosen: number; onChoose: (index: number) => void }) {
  const o = useT().torrent.install.own;
  return (
    <fieldset className="min-w-0">
      <legend className="text-[13px] font-medium text-foreground">{o.which}</legend>
      <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">{o.gameFirst}</p>
      <div className="mt-2 max-h-40 overflow-y-auto">
        {setups.map((s, index) => (
          <label key={s.relativePath} className="flex min-w-0 cursor-pointer items-center gap-3 py-1 text-[13px]">
            <input type="radio" name="install-setup" checked={index === chosen} onChange={() => onChoose(index)} className="size-4 shrink-0 accent-brand-control" />
            <span className="numeric min-w-0 flex-1 truncate text-foreground" title={s.relativePath}>
              {s.relativePath}
            </span>
            <span className="numeric shrink-0 text-[12px] text-muted-foreground"><Figure>{formatSize(s.bytes)}</Figure></span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}

/** At most two things to do in the other window. Shown before it opens, and beside it while it is open. */
export function OwnSteps({ setup, repack, folder }: { setup: SetupInfo | undefined; repack: boolean; folder: string | null }) {
  const o = useT().torrent.install.own;
  const place = setup?.inno ? (
    o.keepFolder
  ) : (
    <span className="min-w-0">
      {o.pickFolder}
      {folder !== null ? <span className="numeric mt-0.5 block break-all text-muted-foreground select-text">{folder}</span> : null}
    </span>
  );
  const steps: { key: string; text: ReactNode }[] = [{ key: "place", text: place }, ...(repack ? [{ key: "untick", text: o.untick }] : [])];
  return (
    <div>
      <p className="text-[13px] font-medium text-foreground">{o.steps}</p>
      <ol className="mt-2.5 space-y-2.5">
        {steps.map(({ key, text }, i) => (
          <li key={key} className="flex items-start gap-3 text-[13px] leading-relaxed text-foreground">
            {steps.length > 1 ? <span className="numeric w-4 shrink-0 text-center text-muted-foreground">{i + 1}</span> : <FolderInput className="mt-0.5 size-4 shrink-0 text-muted-foreground" aria-hidden />}
            {text}
          </li>
        ))}
      </ol>
    </div>
  );
}
