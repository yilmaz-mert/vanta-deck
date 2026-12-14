import { CheckCircle2, CircleAlert, CircleX, Download, Eraser, LoaderCircle, PackageCheck, ScanSearch, Sparkles } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { formatBytes } from "@/app/library";
import { notify } from "@/app/notices";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { EmptyState } from "@/components/ui/empty-state";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { type CacheId, type CacheTarget, type CleanReport, errorMessage, ipc, type RuntimeState, type RuntimeStatus } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { useHub } from "./hub-store";

const STATE_COPY: Record<RuntimeState, { label: string; icon: typeof CheckCircle2; tone: string }> = {
  installed: { label: "Kurulu", icon: CheckCircle2, tone: "text-brand-alt" },
  partial: { label: "Güncellenmeli", icon: CircleAlert, tone: "text-warning" },
  missing: { label: "Eksik", icon: CircleX, tone: "text-destructive" },
};

export function CareTab() {
  const scanRequest = useHub((s) => s.scanRequest);
  const [runtimes, setRuntimes] = useState<RuntimeStatus[] | null>(null);
  const [caches, setCaches] = useState<CacheTarget[] | null>(null);
  const [scanning, setScanning] = useState(false);
  const latest = useRef(0);
  const alive = useRef(false);

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  /** Only the newest scan of a still-mounted tab lands. */
  const scan = () => {
    const id = ++latest.current;
    const current = () => alive.current && id === latest.current;
    setScanning(true);
    Promise.all([ipc.maintenance.runtimes(), ipc.maintenance.scanCaches()])
      .then(([r, c]) => {
        if (!current()) return;
        setRuntimes(r);
        setCaches(c);
      })
      .catch((e: unknown) => {
        if (current()) notify({ tone: "error", title: "Sistem taranamadı", message: errorMessage(e) });
      })
      .finally(() => {
        if (current()) setScanning(false);
      });
  };

  // The palette's "Sistemi tara" (also when it opened this tab): each request runs once.
  useEffect(() => {
    if (useHub.getState().takeScanRequest()) scan();
  }, [scanRequest]);

  if (runtimes === null || caches === null) {
    return (
      <EmptyState
        className="mt-6"
        icon={ScanSearch}
        title="Sistemi tara"
        description="Oyunların istediği Visual C++, .NET ve DirectX bileşenlerini denetler, güvenle silinebilecek önbellekleri ölçer. Hiçbir şey kendiliğinden değişmez."
      >
        <Button className="mt-5" variant="primary" disabled={scanning} onClick={scan}>
          {scanning ? <LoaderCircle className="animate-spin" aria-hidden /> : <ScanSearch aria-hidden />}
          {scanning ? "Taranıyor…" : "Sistemi tara"}
        </Button>
      </EmptyState>
    );
  }

  return (
    <div className="mt-6 flex flex-col gap-3">
      <Panel>
        <PanelHeader
          icon={PackageCheck}
          title="Çalışma zamanları"
          aside={
            <Button size="sm" variant="ghost" disabled={scanning} onClick={scan}>
              {scanning ? <LoaderCircle className="animate-spin" aria-hidden /> : <ScanSearch aria-hidden />}
              {scanning ? "Taranıyor…" : "Yeniden tara"}
            </Button>
          }
        />
        <ul className="grid grid-cols-1 gap-2 px-5 pt-2 pb-5 @2xl:grid-cols-2">
          {runtimes.map((r) => (
            <RuntimeRow key={r.id} runtime={r} />
          ))}
        </ul>
      </Panel>
      <CachePanel caches={caches} onCleaned={() => ipc.maintenance.scanCaches().then(setCaches).catch(() => {})} />
    </div>
  );
}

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

function CachePanel({ caches, onCleaned }: { caches: CacheTarget[]; onCleaned: () => void }) {
  const cleanable = caches.filter((c) => c.path !== null && c.bytes > 0);
  const [selected, setSelected] = useState<Set<CacheId>>(() => new Set(cleanable.filter((c) => c.id !== "userTemp").map((c) => c.id)));
  const [confirming, setConfirming] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [report, setReport] = useState<CleanReport | null>(null);

  const chosen = cleanable.filter((c) => selected.has(c.id));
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
        onCleaned();
      })
      .catch((e: unknown) => notify({ tone: "error", title: "Temizlik yapılamadı", message: errorMessage(e) }))
      .finally(() => setCleaning(false));
  };

  return (
    <Panel>
      <PanelHeader icon={Eraser} title="Güvenli önbellek temizliği" />
      <p className="max-w-[72ch] px-5 text-[13px] leading-relaxed text-muted-foreground">
        Yalnızca yeniden oluşturulabilen önbellekler. Oyun kayıtlarına ve sistem dosyalarına dokunulmaz; kullanımdaki dosyalar atlanır.
      </p>
      <ul className="mt-3 flex flex-col px-2">
        {caches.map((c) => {
          const available = c.path !== null && c.bytes > 0;
          return (
            <li key={c.id} className="border-t border-hairline first:border-t-0">
              <label className={cn("flex items-start gap-3 rounded-lg px-3 py-2.5", available ? "cursor-pointer hover:bg-elevated/50" : "opacity-55")}>
                <input
                  type="checkbox"
                  className="mt-0.5 size-4 shrink-0 accent-brand"
                  disabled={!available}
                  checked={available && selected.has(c.id)}
                  onChange={(e) => toggle(c.id, e.target.checked)}
                />
                <span className="min-w-0 flex-1">
                  <span className="block text-[13px] text-foreground">{c.label}</span>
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
        })}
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
