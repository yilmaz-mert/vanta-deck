import { motion, type Variants } from "framer-motion";
import { Check, CloudUpload, Command, Cpu, Gamepad2 } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { describeGlobalShortcut, useCoreStatus, PALETTE_GLOBAL_KEYS } from "@/app/core-status";
import { useUiStore } from "@/app/ui-store";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { KeyCombo } from "@/components/ui/kbd";
import { PageHeader } from "@/components/ui/page-header";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";
import { ipc } from "@/lib/tauri";

// The page's single orchestrated moment: the bento settles in once per app launch.
let introPlayed = false;

const grid: Variants = { hidden: {}, show: { transition: { staggerChildren: 0.06 } } };
const cell: Variants = {
  hidden: { opacity: 0, y: 8 },
  show: { opacity: 1, y: 0, transition: { duration: 0.42, ease: [0.22, 1, 0.36, 1] } },
};

export function OverviewPage() {
  const [playIntro] = useState(() => !introPlayed);
  useEffect(() => {
    introPlayed = true;
  }, []);

  return (
    <>
      <PageHeader
        title="Genel bakış"
        description="Vanta Deck'in durumu ve hızlı eylemler. Oyunlarını ekledikçe bu sayfa dolacak."
      />
      <motion.div
        className="mt-7 grid grid-cols-12 gap-3"
        variants={grid}
        initial={playIntro ? "hidden" : false}
        animate="show"
      >
        <motion.div variants={cell} className="col-span-12 flex @4xl:col-span-7">
          <RecentGamesCard />
        </motion.div>
        <motion.div variants={cell} className="col-span-12 flex @2xl:col-span-6 @4xl:col-span-5">
          <CloudSaveCard />
        </motion.div>
        <motion.div variants={cell} className="col-span-12 flex @2xl:col-span-6 @4xl:col-span-5">
          <ControlsCard />
        </motion.div>
        <motion.div variants={cell} className="col-span-12 flex @4xl:col-span-7">
          <CoreCard />
        </motion.div>
      </motion.div>
    </>
  );
}

// ── Recent games ──────────────────────────────────────────────────────────

const coverStack = (
  <div aria-hidden className="relative h-[136px] w-[156px] shrink-0">
    <div className="absolute top-3 left-2 h-[112px] w-[76px] -rotate-[9deg] rounded-[10px] border border-dashed border-hairline-strong" />
    <div className="absolute top-3 right-2 h-[112px] w-[76px] rotate-[9deg] rounded-[10px] border border-dashed border-hairline-strong" />
    <div className="absolute top-1 left-1/2 grid h-[120px] w-[80px] -translate-x-1/2 place-items-center rounded-[10px] border border-hairline bg-elevated">
      <Gamepad2 className="size-6 text-faint" strokeWidth={1.5} />
    </div>
  </div>
);

function RecentGamesCard() {
  const navigate = useUiStore((s) => s.navigate);
  return (
    <Panel className="flex-1">
      <PanelHeader icon={Gamepad2} title="Son oynananlar" />
      <div className="flex flex-1 items-center gap-8 px-6 pt-2 pb-6">
        {coverStack}
        <div className="min-w-0 max-w-[40ch]">
          <h3 className="text-[16px] font-medium tracking-[-0.01em] text-foreground">Kütüphanen henüz boş</h3>
          <p className="mt-1.5 text-[13px] leading-relaxed text-muted-foreground">
            Bir oyun klasörü eklediğinde son oynadıkların ve oynama sürelerin burada, tek tıkla başlatılabilir halde
            görünür.
          </p>
          <Button size="sm" className="mt-4" onClick={() => navigate("library")}>
            <Gamepad2 />
            Kütüphaneyi aç
          </Button>
        </div>
      </div>
    </Panel>
  );
}

// ── Cloud Save ────────────────────────────────────────────────────────────

function CloudSaveCard() {
  return (
    <Panel className="flex-1">
      <PanelHeader
        icon={CloudUpload}
        title="Google Drive yedekleme"
        aside={
          <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
            <StatusDot tone="idle" />
            Bağlı değil
          </span>
        }
      />
      <dl className="grid grid-cols-2 gap-x-6 gap-y-4 px-5 pt-3 pb-5">
        <Spec term="Sıkıştırma" value="zstd" />
        <Spec
          term="Saklanan sürüm"
          value={
            <>
              <span className="numeric">5</span> snapshot, oyun başına
            </>
          }
        />
        <Spec term="Bütünlük kontrolü" value="SHA-256" />
        <Spec term="Kimlik bilgisi" value="Windows Credential Manager" />
      </dl>
      <div className="mt-auto flex items-center gap-3 border-t border-hairline px-5 py-3.5">
        <Button size="sm" disabled>
          <CloudUpload />
          Google Drive'ı bağla
        </Button>
        <span className="text-[12px] text-faint">Adım 3'te etkinleşir</span>
      </div>
    </Panel>
  );
}

function Spec({ term, value }: { term: string; value: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="mt-1 text-[13px] text-foreground">{value}</dd>
    </div>
  );
}

// ── Command & tray controls ───────────────────────────────────────────────

function ControlsCard() {
  const setPaletteOpen = useUiStore((s) => s.setPaletteOpen);
  const snapshot = useCoreStatus((s) => s.snapshot);
  const shortcut = describeGlobalShortcut(snapshot);

  return (
    <Panel className="flex-1">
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
      { label: "Oyun kütüphanesi", status: "next" },
      { label: "Cloud Save", status: "planned" },
    ],
  },
  {
    phase: 2,
    items: [
      { label: "Bakım merkezi", status: "planned" },
      { label: "Otomasyon", status: "planned" },
      { label: "Torrent", status: "planned" },
      { label: "Feed takibi", status: "planned" },
    ],
  },
  {
    phase: 3,
    items: [
      { label: "Windows servisi", status: "planned" },
      { label: "DPI ve DNS", status: "planned" },
      { label: "Fan kontrolü", status: "planned" },
    ],
  },
];

function CoreCard() {
  const snapshot = useCoreStatus((s) => s.snapshot);
  const ready = snapshot.state === "ready" ? snapshot : null;
  const placeholder = snapshot.state === "loading" ? "…" : "—";

  return (
    <Panel className="flex-1">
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
        <Stat term="Veri klasörü" title={ready?.info.dataDir}>
          {ready ? ready.info.dataDir : snapshot.state === "offline" ? "Masaüstü uygulamasında görünür" : placeholder}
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

function Stat({ term, title, children }: { term: string; title?: string | undefined; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <dt className="text-[12px] text-faint">{term}</dt>
      <dd className="numeric mt-1 truncate text-[13px] text-foreground" title={title}>
        {children}
      </dd>
    </div>
  );
}
