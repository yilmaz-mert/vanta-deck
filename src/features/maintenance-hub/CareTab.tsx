import {
  ChevronDown,
  CheckCircle2,
  CircleAlert,
  CircleX,
  Download,
  Eraser,
  Info,
  LoaderCircle,
  PackageCheck,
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
import { type CacheId, type CacheTarget, type CleanReport, errorMessage, ipc, type RuntimeState, type RuntimeStatus } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { CATEGORY_LABELS, type CacheCategory, cleanableBytes, cleanableByCategory, defaultSelection, isCleanable, runtimeReadiness, SHADER_CACHES } from "./care";
import { useHub } from "./hub-store";
import { loadMaintenanceStats, rescanCaches, scanSystem, useSystem } from "./system-store";

const STATE_COPY: Record<RuntimeState, { label: string; icon: typeof CheckCircle2; tone: string }> = {
  installed: { label: "Kurulu", icon: CheckCircle2, tone: "text-brand-alt" },
  partial: { label: "Güncellenmeli", icon: CircleAlert, tone: "text-warning" },
  missing: { label: "Eksik", icon: CircleX, tone: "text-destructive" },
};

const CATEGORY_SWATCH: Record<CacheCategory, string> = { shader: "bg-brand", temp: "bg-brand-alt", backups: "bg-faint/55" };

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

  return (
    <div className="mt-4 flex flex-col gap-3">
      <div className="flex items-center justify-end gap-1 text-[12px] text-muted-foreground">
        <span>
          Son tarama: <span className="numeric text-foreground">{formatAgo(care.scannedAt)}</span>
        </span>
        <span aria-hidden className="text-faint">
          ·
        </span>
        <Button size="sm" variant="ghost" disabled={scanning} onClick={() => void scanSystem()}>
          {scanning ? <LoaderCircle className="animate-spin" aria-hidden /> : <ScanSearch aria-hidden />}
          {scanning ? "Taranıyor…" : "Yeniden tara"}
        </Button>
      </div>

      <HealthHero runtimes={care.runtimes} caches={care.caches} />

      <Panel>
        <PanelHeader icon={PackageCheck} title="Çalışma zamanları" />
        <ul className="grid grid-cols-1 gap-2 px-5 pt-2 pb-5 @2xl:grid-cols-2">
          {care.runtimes.map((r) => (
            <RuntimeRow key={r.id} runtime={r} />
          ))}
        </ul>
      </Panel>
      <CachePanel caches={care.caches} />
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
          ) : null}
        </p>
        <p className="mt-auto pt-4 text-[12px] leading-relaxed text-muted-foreground">
          {missing === 0 ? "Visual C++, .NET ve DirectX bileşenlerinin hepsi kurulu." : "Eksik olanların resmî indirme sayfası aşağıda."}
        </p>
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

// ── Caches ────────────────────────────────────────────────────────────────

function CachePanel({ caches }: { caches: CacheTarget[] }) {
  const [selected, setSelected] = useState<Set<CacheId>>(() => defaultSelection(caches));
  const [showAbsent, setShowAbsent] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [report, setReport] = useState<CleanReport | null>(null);

  const present = caches.filter((c) => c.path !== null);
  const absent = caches.filter((c) => c.path === null);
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

  return (
    <Panel>
      <PanelHeader icon={Eraser} title="Güvenli önbellek temizliği" />
      <p className="max-w-[72ch] px-5 text-[13px] leading-relaxed text-muted-foreground">
        Yalnızca yeniden oluşturulabilen önbellekler. Oyun kayıtlarına ve sistem dosyalarına dokunulmaz; kullanımdaki dosyalar atlanır.
        Gölgelendirici önbellekleri işaretsiz başlar: silinirse oyunlar bir sonraki açılışta onları yeniden derler.
      </p>
      <ul className="mt-3 flex flex-col px-2">
        {present.map((c) => (
          <CacheRow key={c.id} cache={c} largest={largest} checked={selected.has(c.id)} onToggle={(on) => toggle(c.id, on)} />
        ))}
        {absent.length > 0 ? (
          <li className="px-1 pt-1">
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
          </li>
        ) : null}
      </ul>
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
            {chosen.some((c) => SHADER_CACHES.has(c.id)) ? (
              <p className="mt-3 flex items-start gap-2 text-[12px] leading-relaxed text-muted-foreground">
                <Info className="mt-0.5 size-3.5 shrink-0" aria-hidden />
                Gölgelendirici önbellekleri seçili: oyunlar ilk açılışta biraz yavaş başlayıp bunları yeniden derler.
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

function CacheRow({ cache: c, largest, checked, onToggle }: { cache: CacheTarget; largest: number; checked: boolean; onToggle: (on: boolean) => void }) {
  const available = isCleanable(c);
  return (
    <li className="relative overflow-hidden rounded-lg">
      {available ? (
        <span aria-hidden className="absolute inset-y-0 left-0 w-full origin-left bg-brand/[0.06]" style={{ transform: `scaleX(${c.bytes / largest})` }} />
      ) : null}
      <label className={cn("relative flex items-start gap-3 px-3 py-2.5", available ? "cursor-pointer hover:bg-elevated/40" : "opacity-55")}>
        <input
          type="checkbox"
          className="mt-0.5 size-4 shrink-0 accent-brand"
          disabled={!available}
          checked={available && checked}
          onChange={(e) => onToggle(e.target.checked)}
        />
        <span className="min-w-0 flex-1">
          <span className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[13px] text-foreground">
            {c.label}
            {SHADER_CACHES.has(c.id) ? (
              <span className="inline-flex h-5 items-center gap-1 rounded-md border border-hairline bg-elevated px-1.5 text-[11px] font-medium text-muted-foreground">
                <Info className="size-3 shrink-0" aria-hidden />
                İlk açılışta yeniden derlenir
              </span>
            ) : null}
          </span>
          <span className="block text-[12px] leading-relaxed text-muted-foreground">{c.description}</span>
          {c.path ? (
            <span className="block truncate text-[12px] text-faint" title={c.path}>
              {c.path}
            </span>
          ) : null}
        </span>
        <span className="numeric shrink-0 pt-0.5 text-[13px] text-foreground">
          {c.path === null ? <span className="text-faint">bu bilgisayarda yok</span> : c.bytes > 0 ? formatBytes(c.bytes) : <span className="text-faint">boş</span>}
        </span>
      </label>
    </li>
  );
}
