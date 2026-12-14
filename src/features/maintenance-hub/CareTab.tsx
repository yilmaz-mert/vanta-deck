import {
  ChevronDown,
  CheckCircle2,
  CircleAlert,
  CircleX,
  Download,
  Eraser,
  FolderOpen,
  Gamepad2,
  Info,
  LoaderCircle,
  PackageCheck,
  Power,
  Rocket,
  ScanSearch,
  Sparkles,
  TriangleAlert,
} from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { formatAgo } from "@/app/cloud";
import { formatBytes } from "@/app/library";
import { notify } from "@/app/notices";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { type CacheId, type CacheTarget, type CleanReport, errorMessage, ipc, type Readiness, type RuntimeState, type RuntimeStatus } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import {
  CATEGORY_LABELS,
  type CacheCategory,
  cleanableBytes,
  cleanableByCategory,
  defaultSelection,
  groupCaches,
  isCleanable,
  isShaderCache,
  missingRuntimes,
  type ReadinessTone,
  readinessLines,
  runtimeReadiness,
  runtimesOpenByDefault,
} from "./care";
import { useHub } from "./hub-store";
import { loadMaintenanceStats, rescanCaches, scanSystem, useSystem } from "./system-store";

const STATE_COPY: Record<RuntimeState, { label: string; icon: typeof CheckCircle2; tone: string }> = {
  installed: { label: "Kurulu", icon: CheckCircle2, tone: "text-brand-alt" },
  partial: { label: "Güncellenmeli", icon: CircleAlert, tone: "text-warning" },
  missing: { label: "Eksik", icon: CircleX, tone: "text-destructive" },
};

const CATEGORY_SWATCH: Record<CacheCategory, string> = { shader: "bg-brand", temp: "bg-brand-alt", apps: "bg-warning", backups: "bg-faint/55" };

export function CareTab() {
  const care = useSystem((s) => s.care);
  const scanning = useSystem((s) => s.scanning);
  const scanRequest = useHub((s) => s.scanRequest);

  // Opening the tab scans on its own when there is no scan in memory; the
  // palette's "Sistemi tara" (also when it opened this tab) scans again, once per request.
  useEffect(() => {
    const { care: current, scanning: running } = useSystem.getState();
    if (useHub.getState().takeScanRequest()) void scanSystem();
    else if (current === null && !running) void scanSystem();
  }, [scanRequest]);

  useEffect(() => loadMaintenanceStats(), []);

  if (care === null) {
    return scanning ? (
      <Panel className="mt-6">
        <div className="flex items-center gap-3 px-6 py-8" aria-live="polite">
          <LoaderCircle className="size-5 shrink-0 animate-spin text-brand" aria-hidden />
          <div>
            <p className="text-[14px] font-medium text-foreground">Sistem taranıyor…</p>
            <p className="mt-0.5 text-[13px] text-muted-foreground">Çalışma zamanları denetleniyor, önbellek boyutları ölçülüyor. Hiçbir şey değiştirilmiyor.</p>
          </div>
        </div>
      </Panel>
    ) : (
      <EmptyState
        className="mt-6"
        icon={ScanSearch}
        title="Tarama tamamlanamadı"
        description="Oyunların istediği Visual C++, .NET ve DirectX bileşenleri denetlenir, güvenle silinebilecek önbellekler ölçülür. Hiçbir şey kendiliğinden değişmez."
      >
        <Button className="mt-5" variant="primary" onClick={() => void scanSystem()}>
          <ScanSearch aria-hidden />
          Yeniden dene
        </Button>
      </EmptyState>
    );
  }

  const missing = missingRuntimes(care.runtimes);
  return (
    <div className="mt-5 flex flex-col gap-3">
      <HealthHero runtimes={care.runtimes} caches={care.caches} />

      {/* Only when something is missing: every runtime with its official download. */}
      {runtimesOpenByDefault(care.runtimes) ? (
        <Panel className="border-warning/35">
          <PanelHeader icon={PackageCheck} title={`Çalışma zamanları · ${missing.length} eksik`} />
          <ul className="grid grid-cols-1 gap-2 px-5 pt-2 pb-5 @2xl:grid-cols-2">
            {care.runtimes.map((r) => (
              <RuntimeRow key={r.id} runtime={r} />
            ))}
          </ul>
        </Panel>
      ) : null}

      <div className="grid grid-cols-1 gap-3 @5xl:grid-cols-12">
        <ReadinessPanel className="@5xl:col-span-5" />
        <CachePanel className="@5xl:col-span-7" caches={care.caches} />
      </div>
    </div>
  );
}

// ── Three-card health hero ────────────────────────────────────────────────

function HeroCard({ icon: Icon, label, children }: { icon: typeof PackageCheck; label: string; children: ReactNode }) {
  return (
    <article className="flex min-w-0 flex-col rounded-[14px] border border-hairline bg-surface p-5">
      <p className="flex items-center gap-2 text-[12px] text-faint">
        <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden />
        {label}
      </p>
      {children}
    </article>
  );
}

function HealthHero({ runtimes, caches }: { runtimes: RuntimeStatus[]; caches: CacheTarget[] }) {
  const stats = useSystem((s) => s.stats);
  const [versionsOpen, setVersionsOpen] = useState(false);
  const { ready, total, missing } = runtimeReadiness(runtimes);
  const cleanable = cleanableBytes(caches);
  const categories = cleanableByCategory(caches);

  return (
    <section aria-label="Sistem sağlığı" className="grid grid-cols-1 gap-3 @3xl:grid-cols-3">
      <HeroCard icon={PackageCheck} label="Çalışma zamanları">
        <p className="mt-3 flex flex-wrap items-baseline gap-x-2 gap-y-1">
          <span className="numeric text-[28px] leading-none font-semibold tracking-[-0.02em] text-foreground">
            {ready}/{total}
          </span>
          <span className="text-[13px] text-muted-foreground">Hazır</span>
          {missing > 0 ? (
            <span className="numeric inline-flex h-6 items-center gap-1.5 rounded-md border border-warning/40 bg-warning/10 px-2 text-[12px] font-medium text-warning">
              <TriangleAlert className="size-3.5" aria-hidden />
              {missing} eksik
            </span>
          ) : (
            <span className="numeric inline-flex h-6 items-center gap-1.5 rounded-md border border-brand-alt/30 bg-brand-alt/10 px-2 text-[12px] font-medium text-brand-alt">
              <CheckCircle2 className="size-3.5" aria-hidden />
              {ready}/{total} Hazır
            </span>
          )}
        </p>
        {missing === 0 ? (
          <>
            <button
              type="button"
              aria-expanded={versionsOpen}
              onClick={() => setVersionsOpen((v) => !v)}
              className="mt-auto flex items-center gap-1.5 self-start rounded pt-4 text-[12px] text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
            >
              <ChevronDown className={cn("size-3.5 transition-transform", versionsOpen && "rotate-180")} aria-hidden />
              {versionsOpen ? "Sürümleri gizle" : "Sürümleri gör"}
            </button>
            {versionsOpen ? (
              <ul className="mt-2 flex flex-col gap-1.5 border-t border-hairline pt-2.5 text-[12px]">
                {runtimes.map((r) => (
                  <li key={r.id} className="flex items-baseline gap-3">
                    <span className="min-w-0 flex-1 truncate text-foreground">{r.name}</span>
                    <span className="numeric shrink-0 text-muted-foreground">{r.detail}</span>
                  </li>
                ))}
              </ul>
            ) : null}
          </>
        ) : (
          <p className="mt-auto pt-4 text-[12px] leading-relaxed text-muted-foreground">Eksik olanların resmî indirme sayfası aşağıda.</p>
        )}
      </HeroCard>

      <HeroCard icon={Eraser} label="Temizlenebilir alan">
        <p className="numeric mt-3 text-[28px] leading-none font-semibold tracking-[-0.02em] text-foreground">{formatBytes(cleanable)}</p>
        <div
          role="img"
          aria-label={`Temizlenebilir alan dağılımı: ${categories.map((c) => `${CATEGORY_LABELS[c.category]} ${formatBytes(c.bytes)}`).join(", ") || "yok"}`}
          className="mt-4 flex h-2 w-full overflow-hidden rounded-full bg-elevated ring-1 ring-hairline ring-inset"
        >
          {categories.map((c) => (
            <span key={c.category} className={cn("h-full border-r border-canvas/70 last:border-r-0", CATEGORY_SWATCH[c.category])} style={{ width: `${(c.bytes / cleanable) * 100}%` }} />
          ))}
        </div>
        {categories.length > 0 ? (
          <ul className="mt-3 flex flex-wrap gap-x-4 gap-y-1 text-[12px] text-muted-foreground">
            {categories.map((c) => (
              <li key={c.category} className="flex items-center gap-1.5">
                <span aria-hidden className={cn("size-2 rounded-[3px]", CATEGORY_SWATCH[c.category])} />
                {CATEGORY_LABELS[c.category]}
                <span className="numeric text-foreground">{formatBytes(c.bytes)}</span>
              </li>
            ))}
          </ul>
        ) : (
          <p className="mt-3 text-[12px] text-muted-foreground">Şu an temizlenecek bir şey yok.</p>
        )}
      </HeroCard>

      <HeroCard icon={Sparkles} label="Toplam kurtarılan">
        <p className="numeric mt-3 text-[28px] leading-none font-semibold tracking-[-0.02em] text-foreground">{stats ? formatBytes(stats.totalFreedBytes) : "…"}</p>
        <p className="mt-auto pt-4 text-[12px] leading-relaxed text-muted-foreground">
          {stats && stats.cleanRuns > 0 ? (
            <>
              <span className="numeric text-foreground">{stats.cleanRuns}</span> temizlikte, son temizlik{" "}
              <span className="numeric">{formatAgo(stats.lastCleanedAt)}</span>
            </>
          ) : (
            "Vanta Deck ile temizlediğin alan burada birikir."
          )}
        </p>
      </HeroCard>
    </section>
  );
}

// ── Runtimes ──────────────────────────────────────────────────────────────

function RuntimeRow({ runtime }: { runtime: RuntimeStatus }) {
  const state = STATE_COPY[runtime.state];
  const Icon = state.icon;
  const openDownload = () =>
    ipc.maintenance
      .openRuntimeDownload(runtime.id)
      .catch((e: unknown) => notify({ tone: "error", title: "İndirme sayfası açılamadı", message: errorMessage(e) }));
  return (
    <li className="flex items-start gap-3 rounded-xl border border-hairline bg-canvas/40 px-4 py-3">
      <Icon className={cn("mt-0.5 size-4 shrink-0", state.tone)} aria-hidden />
      <div className="min-w-0 flex-1">
        <p className="flex flex-wrap items-baseline gap-x-2 text-[13px]">
          <span className="font-medium text-foreground">{runtime.name}</span>
          <span className={cn("text-[12px]", state.tone)}>{state.label}</span>
        </p>
        <p className="numeric mt-0.5 text-[12px] break-words text-muted-foreground">{runtime.detail}</p>
      </div>
      {runtime.state !== "installed" ? (
        <Button size="sm" variant="secondary" onClick={() => void openDownload()} title="Microsoft'un resmi indirme sayfasını açar">
          <Download aria-hidden />
          İndir
        </Button>
      ) : null}
    </li>
  );
}

// ── System & game readiness (read-only) ──────────────────────────────────

const TONE_DOT: Record<ReadinessTone, string> = {
  good: "bg-brand-alt ring-[3px] ring-brand-alt/15",
  attention: "bg-warning ring-[3px] ring-warning/15",
  unknown: "bg-faint",
};

function ReadinessPanel({ className }: { className?: string }) {
  const readiness = useSystem((s) => s.readiness);
  const [startupOpen, setStartupOpen] = useState(false);

  return (
    <Panel className={className}>
      <PanelHeader icon={Gamepad2} title="Sistem & Oyun Hazırlığı" />
      <p className="px-5 text-[12px] leading-relaxed text-muted-foreground">Windows'un oyunlar için önemli ayarları. Yalnızca okunur: hiçbir şey değiştirilmez, yönetici izni gerekmez.</p>
      {readiness === null ? (
        <p className="px-5 pt-4 pb-5 text-[13px] text-muted-foreground">Okunuyor…</p>
      ) : (
        <>
          <ul className="mt-3 flex flex-col px-2">
            {readinessLines(readiness).map((line) => (
              <li key={line.label} className="flex items-center gap-3 rounded-lg px-3 py-2.5" title={line.hint}>
                <span aria-hidden className={cn("size-1.5 shrink-0 rounded-full", TONE_DOT[line.tone])} />
                <span className="min-w-0 flex-1 truncate text-[13px] text-foreground">{line.label}</span>
                <span className={cn("numeric shrink-0 text-[13px]", line.tone === "attention" ? "text-warning" : "text-muted-foreground")}>{line.value}</span>
              </li>
            ))}
          </ul>
          <StartupList readiness={readiness} open={startupOpen} onToggle={() => setStartupOpen((v) => !v)} />
        </>
      )}
    </Panel>
  );
}

function StartupList({ readiness, open, onToggle }: { readiness: Readiness; open: boolean; onToggle: () => void }) {
  const count = readiness.startup.length;
  return (
    <div className="mt-1 border-t border-hairline px-2 pt-1 pb-3">
      <button
        type="button"
        aria-expanded={open}
        disabled={count === 0}
        onClick={onToggle}
        className="flex w-full items-center gap-3 rounded-lg px-3 py-2.5 text-left outline-none hover:bg-elevated/40 focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-default disabled:hover:bg-transparent"
      >
        <Rocket className="size-4 shrink-0 text-muted-foreground" aria-hidden />
        <span className="min-w-0 flex-1 text-[13px] text-foreground">Başlangıç uygulamaları</span>
        <span className="numeric shrink-0 text-[13px] text-muted-foreground">{count === 0 ? "Yok" : `${count} kayıt`}</span>
        {count > 0 ? <ChevronDown className={cn("size-3.5 shrink-0 text-faint transition-transform", open && "rotate-180")} aria-hidden /> : null}
      </button>
      {open && count > 0 ? (
        <>
          <ul className="mx-3 mt-1 max-h-56 overflow-y-auto rounded-lg border border-hairline bg-canvas/40">
            {readiness.startup.map((item) => (
              <li key={item.name} className="flex items-baseline gap-3 border-t border-hairline px-3 py-1.5 text-[12px] first:border-t-0">
                <span className="min-w-0 flex-1 truncate text-foreground" title={item.name}>
                  {item.name}
                </span>
                <span className="numeric max-w-[45%] shrink-0 truncate text-muted-foreground" title={item.program}>
                  {item.program || "—"}
                </span>
              </li>
            ))}
          </ul>
          <p className="mx-3 mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-faint">
            <Power className="mt-0.5 size-3.5 shrink-0" aria-hidden />
            Salt okunur özet: kullanıcı kayıt defteri `Run` anahtarı. Kaldırmak için Görev Yöneticisi › Başlangıç.
          </p>
        </>
      ) : null}
    </div>
  );
}

// ── Caches ────────────────────────────────────────────────────────────────

function CachePanel({ caches, className }: { caches: CacheTarget[]; className?: string }) {
  const [selected, setSelected] = useState<Set<CacheId>>(() => defaultSelection(caches));
  const [showAbsent, setShowAbsent] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [report, setReport] = useState<CleanReport | null>(null);

  const present = caches.filter((c) => c.path !== null);
  const absent = caches.filter((c) => c.path === null);
  const groups = groupCaches(present);
  const largest = Math.max(1, ...present.map((c) => c.bytes));
  const chosen = caches.filter((c) => isCleanable(c) && selected.has(c.id));
  const chosenBytes = chosen.reduce((sum, c) => sum + c.bytes, 0);
  const toggle = (id: CacheId, on: boolean) =>
    setSelected((s) => {
      const next = new Set(s);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });

  const clean = () => {
    setCleaning(true);
    ipc.maintenance
      .cleanCaches(chosen.map((c) => c.id))
      .then((r) => {
        setReport(r);
        setConfirming(false);
        notify({ tone: "success", title: `${formatBytes(r.total.freedBytes)} boşaltıldı`, message: `${r.total.removedFiles} dosya silindi.` });
        void rescanCaches();
        loadMaintenanceStats();
      })
      .catch((e: unknown) => notify({ tone: "error", title: "Temizlik yapılamadı", message: errorMessage(e) }))
      .finally(() => setCleaning(false));
  };

  const rows = (list: CacheTarget[]) =>
    list.map((c) => <CacheRow key={c.id} cache={c} largest={largest} checked={selected.has(c.id)} onToggle={(on) => toggle(c.id, on)} />);

  return (
    <Panel className={className}>
      <PanelHeader icon={Eraser} title="Güvenli önbellek temizliği" />
      <p className="max-w-[72ch] px-5 text-[12px] leading-relaxed text-muted-foreground">
        Yalnızca yeniden oluşturulabilen önbellekler. Oyun kayıtlarına ve sistem dosyalarına dokunulmaz; kullanımdaki dosyalar atlanır.
      </p>

      {groups.safe.length > 0 ? (
        <section aria-label="Güvenli Temizlik" className="mt-3">
          <GroupHeading title="Güvenli Temizlik" note="Geçici dosyalar, launcher önbellekleri, eski yedekler" />
          <ul className="flex flex-col px-2">{rows(groups.safe)}</ul>
        </section>
      ) : null}
      {groups.shader.length > 0 ? (
        <section aria-label="Gölgelendirici Önbelleği" className="mt-3">
          <GroupHeading title="Gölgelendirici Önbelleği" note="Varsayılan işaretsiz" warn="İlk açılışta yeniden derlenir" />
          <ul className="flex flex-col px-2">{rows(groups.shader)}</ul>
        </section>
      ) : null}

      {absent.length > 0 ? (
        <div className="px-3 pt-1">
          <button
            type="button"
            aria-expanded={showAbsent}
            onClick={() => setShowAbsent((v) => !v)}
            className="flex w-full items-center gap-2 rounded-lg px-2 py-2 text-left text-[12px] text-faint outline-none hover:bg-elevated/50 hover:text-muted-foreground focus-visible:ring-2 focus-visible:ring-ring"
          >
            <ChevronDown className={cn("size-3.5 transition-transform", showAbsent && "rotate-180")} aria-hidden />
            {showAbsent ? "Bulunmayan hedefleri gizle" : `Bulunmayan ${absent.length} hedefi göster`}
            <span className="ml-auto">Bu bilgisayarda yok</span>
          </button>
          {showAbsent ? (
            <ul className="pb-1">
              {absent.map((c) => (
                <CacheRow key={c.id} cache={c} largest={largest} checked={false} onToggle={() => {}} />
              ))}
            </ul>
          ) : null}
        </div>
      ) : null}

      <footer className="mt-2 flex flex-wrap items-center gap-3 border-t border-hairline px-5 py-3.5">
        {report ? (
          <p className="flex items-center gap-2 text-[13px] text-muted-foreground" aria-live="polite">
            <Sparkles className="size-4 text-brand-alt" aria-hidden />
            Son temizlik: <span className="numeric text-foreground">{formatBytes(report.total.freedBytes)}</span> kazanıldı
            {report.total.skippedFiles > 0 ? (
              <span>
                , <span className="numeric">{report.total.skippedFiles}</span> dosya kullanımda olduğu için atlandı
              </span>
            ) : null}
          </p>
        ) : (
          <p className="text-[13px] text-muted-foreground">
            Seçilen: <span className="numeric text-foreground">{formatBytes(chosenBytes)}</span>
          </p>
        )}
        <Button className="ml-auto" variant="primary" disabled={chosen.length === 0} onClick={() => setConfirming(true)}>
          <Eraser aria-hidden />
          Seçilenleri temizle
        </Button>
      </footer>

      <Dialog open={confirming} onOpenChange={(open) => !cleaning && setConfirming(open)}>
        <DialogContent size="sm" title="Önbellekler temizlensin mi?" description="Bu dosyalar silinir; oyunlar ve sürücüler gerektiğinde yeniden oluşturur.">
          <DialogBody>
            <ul className="flex flex-col gap-1.5 text-[13px]">
              {chosen.map((c) => (
                <li key={c.id} className="flex items-baseline gap-3">
                  <span className="min-w-0 flex-1 truncate text-foreground">{c.label}</span>
                  <span className="numeric text-muted-foreground">{formatBytes(c.bytes)}</span>
                </li>
              ))}
            </ul>
            {chosen.some(isShaderCache) ? (
              <p className="mt-3 flex items-start gap-2 text-[12px] leading-relaxed text-muted-foreground">
                <Info className="mt-0.5 size-3.5 shrink-0" aria-hidden />
                Gölgelendirici önbellekleri seçili: oyunlar ilk açılışta biraz yavaş başlayıp bunları yeniden derler.
              </p>
            ) : null}
            {chosen.some((c) => c.id === "discordCache" || c.id === "steamHtml" || c.id === "epicWeb") ? (
              <p className="mt-3 flex items-start gap-2 text-[12px] leading-relaxed text-muted-foreground">
                <Info className="mt-0.5 size-3.5 shrink-0" aria-hidden />
                Açık olan Steam, Epic ya da Discord'un kullandığı dosyalar atlanır; hesap oturumlarına dokunulmaz.
              </p>
            ) : null}
            <p className="mt-3 border-t border-hairline pt-3 text-[13px] text-muted-foreground">
              Toplam <span className="numeric text-foreground">{formatBytes(chosenBytes)}</span>. Kullanımdaki dosyalar atlanır.
            </p>
          </DialogBody>
          <DialogFooter className="justify-end">
            <DialogClose asChild>
              <Button variant="ghost" disabled={cleaning}>
                Vazgeç
              </Button>
            </DialogClose>
            <Button variant="primary" disabled={cleaning} onClick={clean}>
              {cleaning ? <LoaderCircle className="animate-spin" aria-hidden /> : <Eraser aria-hidden />}
              {cleaning ? "Temizleniyor…" : "Temizle"}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Panel>
  );
}

function GroupHeading({ title, note, warn }: { title: string; note: string; warn?: string }) {
  return (
    <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 px-5 pb-1.5">
      <h3 className="text-[12px] font-medium tracking-[0.01em] text-foreground">{title}</h3>
      <span className="text-[12px] text-faint">{note}</span>
      {warn ? (
        <span className="inline-flex h-5 items-center gap-1 rounded-md border border-warning/30 bg-warning/[0.08] px-1.5 text-[11px] font-medium text-warning">
          <Info className="size-3 shrink-0" aria-hidden />
          {warn}
        </span>
      ) : null}
    </div>
  );
}

/**
 * One cache: checkbox, name and description, then on the right the size and
 * a fixed-width (`w-24`) mini bar of its share of the biggest cache. The
 * path is not in the row: it is the tooltip of the open-folder button.
 */
function CacheRow({ cache: c, largest, checked, onToggle }: { cache: CacheTarget; largest: number; checked: boolean; onToggle: (on: boolean) => void }) {
  const available = isCleanable(c);
  const openFolder = () => {
    if (c.path) ipc.storage.openFolder(c.path).catch((e: unknown) => notify({ tone: "error", title: "Klasör açılamadı", message: errorMessage(e) }));
  };
  return (
    <li className="flex items-center gap-1 rounded-lg hover:bg-elevated/40">
      <label className={cn("flex min-w-0 flex-1 items-start gap-3 px-3 py-2.5", available ? "cursor-pointer" : "cursor-default opacity-55")}>
        <input
          type="checkbox"
          className="mt-0.5 size-4 shrink-0 accent-brand"
          disabled={!available}
          checked={available && checked}
          onChange={(e) => onToggle(e.target.checked)}
        />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-[13px] text-foreground">{c.label}</span>
          <span className="block text-[12px] leading-relaxed text-muted-foreground">{c.description}</span>
        </span>
      </label>
      <div className="flex shrink-0 items-center gap-2.5 pr-1">
        <span className="numeric w-[64px] text-right text-[13px] text-foreground">
          {c.path === null ? <span className="text-faint">yok</span> : c.bytes > 0 ? formatBytes(c.bytes) : <span className="text-faint">boş</span>}
        </span>
        <span aria-hidden className="h-1 w-24 shrink-0 overflow-hidden rounded-full bg-elevated">
          <span className="block h-full origin-left rounded-full bg-brand/80" style={{ transform: `scaleX(${available ? c.bytes / largest : 0})` }} />
        </span>
        {c.path ? (
          <Button size="icon" variant="ghost" className="size-7" aria-label={`${c.label} klasörünü aç`} title={c.path} onClick={openFolder}>
            <FolderOpen aria-hidden />
          </Button>
        ) : (
          <span className="size-7 shrink-0" />
        )}
      </div>
    </li>
  );
}
