import { Check, Command, Cpu } from "lucide-react";
import type { ReactNode } from "react";
import { describeGlobalShortcut, openDataDir, PALETTE_GLOBAL_KEYS, useCoreStatus } from "@/app/core-status";
import { useUiStore } from "@/app/ui-store";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { KeyCombo } from "@/components/ui/kbd";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { PathActions } from "@/components/ui/path-actions";
import { StatusDot } from "@/components/ui/status-dot";
import { type Messages, useT } from "@/i18n";
import { ipc } from "@/lib/tauri";

/** "Komut ve tepsi" and "Çekirdek ve yol haritası": developer/diagnostic cards that used to sit on the overview. */

// ── Command & tray controls ───────────────────────────────────────────────

export function ControlsSection() {
  const setPaletteOpen = useUiStore((s) => s.setPaletteOpen);
  const snapshot = useCoreStatus((s) => s.snapshot);
  const t = useT().settings.controls;
  const shortcut = describeGlobalShortcut(snapshot);

  return (
    <Panel data-setting="controls">
      <PanelHeader icon={Command} title={t.title} />
      <ul className="flex flex-col px-5 pb-2">
        <ControlRow
          title={t.palette}
          description={t.paletteHint}
          control={
            <Button size="sm" onClick={() => setPaletteOpen(true)}>
              {t.open}
              <KeyCombo keys={["Ctrl", "K"]} />
            </Button>
          }
        />
        <ControlRow
          title={t.widget}
          description={t.widgetHint}
          control={
            <Button
              size="sm"
              onClick={() => {
                ipc.toggleTrayWidget().catch((err: unknown) => console.error("toggle widget failed", err));
              }}
            >
              {t.show}
            </Button>
          }
        />
        <ControlRow
          title={t.globalShortcut}
          description={shortcut.description}
          control={
            <span className="flex flex-col items-end gap-1.5">
              <KeyCombo keys={PALETTE_GLOBAL_KEYS} />
              <span className="flex items-center gap-1.5 text-[12px] text-muted-foreground">
                <StatusDot tone={shortcut.tone} />
                {shortcut.label}
              </span>
            </span>
          }
        />
      </ul>
    </Panel>
  );
}

function ControlRow({ title, description, control }: { title: string; description: string; control: ReactNode }) {
  return (
    <li className="flex items-center gap-4 border-b border-hairline py-3.5 last:border-b-0">
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium text-foreground">{title}</p>
        <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">{description}</p>
      </div>
      {control}
    </li>
  );
}

// ── Core & roadmap ────────────────────────────────────────────────────────

type RoadmapStatus = "done" | "next" | "planned";

type RoadmapItem = keyof Messages["settings"]["core"]["roadmap"];

const ROADMAP: ReadonlyArray<{ phase: number; items: ReadonlyArray<{ id: RoadmapItem; status: RoadmapStatus }> }> = [
  {
    phase: 1,
    items: [
      { id: "shell", status: "done" },
      { id: "palette", status: "done" },
      { id: "tray", status: "done" },
      { id: "library", status: "done" },
      { id: "cloud", status: "done" },
      { id: "repacks", status: "done" },
      { id: "torrent", status: "done" },
    ],
  },
  {
    phase: 2,
    items: [
      { id: "storage", status: "done" },
      { id: "maintenance", status: "done" },
      { id: "automation", status: "done" },
    ],
  },
  {
    phase: 3,
    items: [
      { id: "dns", status: "done" },
      { id: "dpi", status: "done" },
      { id: "service", status: "done" },
      { id: "fans", status: "done" },
    ],
  },
];

export function CoreSection() {
  const snapshot = useCoreStatus((s) => s.snapshot);
  const ready = snapshot.state === "ready" ? snapshot : null;
  const placeholder = snapshot.state === "loading" ? "…" : "—";
  const m = useT();
  const t = m.settings.core;
  const desktopOnly = m.settings.data.desktopOnly;

  return (
    <Panel data-setting="core">
      <PanelHeader icon={Cpu} title={t.title} />
      <dl className="grid grid-cols-[auto_auto_minmax(0,1fr)] gap-x-8 px-5 pt-3 pb-4">
        <Stat term={t.version}>{ready ? `v${ready.info.version}` : placeholder}</Stat>
        <Stat term={t.eventBus}>
          {ready ? (
            <>
              {ready.core.eventBus.subscribers}
              <span className="font-sans text-muted-foreground">{t.subscribersCapacity}</span>
              {ready.core.eventBus.capacity}
            </>
          ) : (
            placeholder
          )}
        </Stat>
        <Stat term={t.dataFolder}>
          {ready ? (
            <PathActions path={ready.info.dataDir} onOpen={openDataDir} />
          ) : snapshot.state === "offline" ? (
            desktopOnly
          ) : (
            placeholder
          )}
        </Stat>
      </dl>
      <div className="mt-auto flex flex-col gap-3 border-t border-hairline px-5 py-4">
        {ROADMAP.map((row) => (
          <div key={row.phase} className="flex items-start gap-4">
            <span className="w-14 shrink-0 pt-[3px] text-[12px] text-faint">{t.phase(row.phase)}</span>
            <ul className="flex flex-wrap gap-1.5">
              {row.items.map((item) => (
                <li key={item.id}>
                  <Badge tone={item.status}>
                    {item.status === "done" ? <Check aria-hidden /> : null}
                    {t.roadmap[item.id]}
                    {item.status === "next" ? <span className="text-faint">{t.next}</span> : null}
                  </Badge>
                </li>
              ))}
            </ul>
          </div>
        ))}
      </div>
    </Panel>
  );
}

function Stat({ term, children }: { term: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="numeric mt-1 truncate text-[13px] text-foreground">
        {children}
      </dd>
    </div>
  );
}
