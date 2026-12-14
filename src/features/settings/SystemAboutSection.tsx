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
import { ipc } from "@/lib/tauri";

/** "Komut ve tepsi" and "Çekirdek ve yol haritası": developer/diagnostic cards that used to sit on the overview. */

// ── Command & tray controls ───────────────────────────────────────────────

export function ControlsSection() {
  const setPaletteOpen = useUiStore((s) => s.setPaletteOpen);
  const snapshot = useCoreStatus((s) => s.snapshot);
  const shortcut = describeGlobalShortcut(snapshot);

  return (
    <Panel>
      <PanelHeader icon={Command} title="Komut ve tepsi" />
      <ul className="flex flex-col px-5 pb-2">
        <ControlRow
          title="Komut paleti"
          description="Sayfalara ve pencere eylemlerine klavyeden ulaş."
          control={
            <Button size="sm" onClick={() => setPaletteOpen(true)}>
              Aç
              <KeyCombo keys={["Ctrl", "K"]} />
            </Button>
          }
        />
        <ControlRow
          title="Mini widget"
          description="Tepsi panelini ekranın sağ altında aç."
          control={
            <Button
              size="sm"
              onClick={() => {
                ipc.toggleTrayWidget().catch((err: unknown) => console.error("toggle widget failed", err));
              }}
            >
              Göster
            </Button>
          }
        />
        <ControlRow
          title="Global kısayol"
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

const ROADMAP: ReadonlyArray<{ phase: number; items: ReadonlyArray<{ label: string; status: RoadmapStatus }> }> = [
  {
    phase: 1,
    items: [
      { label: "Uygulama kabuğu", status: "done" },
      { label: "Komut paleti", status: "done" },
      { label: "Sistem tepsisi", status: "done" },
      { label: "Oyun kütüphanesi", status: "done" },
      { label: "Cloud Save", status: "done" },
      { label: "Repack oyunlar", status: "done" },
      { label: "Torrent", status: "done" },
    ],
  },
  {
    phase: 2,
    items: [
      { label: "Depolama analizi", status: "done" },
      { label: "Bakım merkezi", status: "done" },
      { label: "Otomasyon", status: "done" },
    ],
  },
  {
    phase: 3,
    items: [
      { label: "Windows servisi", status: "next" },
      { label: "DPI ve DNS", status: "planned" },
      { label: "Fan kontrolü", status: "planned" },
    ],
  },
];

export function CoreSection() {
  const snapshot = useCoreStatus((s) => s.snapshot);
  const ready = snapshot.state === "ready" ? snapshot : null;
  const placeholder = snapshot.state === "loading" ? "…" : "—";

  return (
    <Panel>
      <PanelHeader icon={Cpu} title="Çekirdek ve yol haritası" />
      <dl className="grid grid-cols-[auto_auto_minmax(0,1fr)] gap-x-8 px-5 pt-3 pb-4">
        <Stat term="Sürüm">{ready ? `v${ready.info.version}` : placeholder}</Stat>
        <Stat term="Event bus">
          {ready ? (
            <>
              {ready.core.eventBus.subscribers}
              <span className="font-sans text-muted-foreground"> abone, kapasite </span>
              {ready.core.eventBus.capacity}
            </>
          ) : (
            placeholder
          )}
        </Stat>
        <Stat term="Veri klasörü">
          {ready ? (
            <PathActions path={ready.info.dataDir} onOpen={openDataDir} />
          ) : snapshot.state === "offline" ? (
            "Masaüstü uygulamasında görünür"
          ) : (
            placeholder
          )}
        </Stat>
      </dl>
      <div className="mt-auto flex flex-col gap-3 border-t border-hairline px-5 py-4">
        {ROADMAP.map((row) => (
          <div key={row.phase} className="flex items-start gap-4">
            <span className="w-11 shrink-0 pt-[3px] text-[12px] text-faint">Faz {row.phase}</span>
            <ul className="flex flex-wrap gap-1.5">
              {row.items.map((item) => (
                <li key={item.label}>
                  <Badge tone={item.status}>
                    {item.status === "done" ? <Check aria-hidden /> : null}
                    {item.label}
                    {item.status === "next" ? <span className="text-faint">sırada</span> : null}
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
