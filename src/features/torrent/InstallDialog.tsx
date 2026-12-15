import { CircleAlert, FolderOpen, FolderSearch, LibraryBig, PackageOpen, RotateCcw, ShieldCheck, Trash2 } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { requestScan } from "@/app/library";
import { notify } from "@/app/notices";
import { formatSize, useTorrents } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Field, Input } from "@/components/ui/input";
import { ScanBeam } from "@/components/ui/scan-beam";
import { Segmented } from "@/components/ui/segmented";
import {
  type CompletedDownload,
  dialogs,
  errorMessage,
  type InstallMode,
  type InstallProgress,
  type InstallTarget,
  IpcCallError,
  ipc,
  type SetupInfo,
  type VerifyReport,
} from "@/lib/tauri";
import { cn } from "@/lib/utils";

const MODES: Record<InstallMode, string> = { standard: "Önerilen (Standart)", silent: "Sessiz Mod (Deneysel)" };

/**
 * The repack installer assistant. Nothing runs until "Kurulumu Başlat":
 * Rust finds the download's own `setup.exe` by id, checks the install
 * folder and builds the Inno Setup arguments itself.
 */
export function InstallDialog({ item, onClose }: { item: CompletedDownload | null; onClose: () => void }) {
  const setup = item?.setup ?? null;
  return (
    <Dialog open={item !== null && setup !== null} onOpenChange={(open) => (open ? undefined : onClose())}>
      {item && setup ? (
        <DialogContent title="Kurulum yardımcısı" description={item.name} size="md">
          <InstallFlow key={item.id} item={item} setup={setup} onClose={onClose} />
        </DialogContent>
      ) : null}
    </Dialog>
  );
}

function InstallFlow({ item, setup, onClose }: { item: CompletedDownload; setup: SetupInfo; onClose: () => void }) {
  const install = useTorrents((s) => (s.install?.completedId === item.id ? s.install : null));
  if (install?.phase === "running") return <RunningView install={install} onClose={onClose} />;
  if (install?.phase === "finished") return <FinishedView item={item} install={install} onClose={onClose} />;
  return <SetupView item={item} setup={setup} onClose={onClose} />;
}

// ── Before: folder, mode, optional MD5 check ──────────────────────────────

type TargetCheck = { state: "idle" } | { state: "checking" } | { state: "ok"; target: InstallTarget } | { state: "error"; message: string };

const joinPath = (base: string, name: string) => `${base.replace(/[\\/]+$/, "")}\\${name}`;

function SetupView({ item, setup, onClose }: { item: CompletedDownload; setup: SetupInfo; onClose: () => void }) {
  const [target, setTarget] = useState("");
  const [check, setCheck] = useState<TargetCheck>({ state: "idle" });
  const [mode, setMode] = useState<InstallMode>("standard");
  const [report, setReport] = useState<VerifyReport | null>(null);
  const [verifying, setVerifying] = useState(false);
  const [starting, setStarting] = useState(false);

  // Default: the library folder scanned last, plus a clean game name.
  useEffect(() => {
    let gone = false;
    ipc.library
      .scanRoots()
      .then((roots) => {
        const latest = [...roots].sort((a, b) => b.addedAt - a.addedAt)[0];
        if (!gone && latest) setTarget((t) => (t === "" ? joinPath(latest.path, setup.suggestedName) : t));
      })
      .catch(() => {});
    return () => {
      gone = true;
    };
  }, [setup.suggestedName]);

  // Rust checks every typed folder (after a short pause) and reads the drive's free space.
  useEffect(() => {
    const path = target.trim();
    if (path === "") {
      setCheck({ state: "idle" });
      return;
    }
    let gone = false;
    setCheck({ state: "checking" });
    const timer = window.setTimeout(() => {
      ipc.torrents
        .installTarget(path)
        .then((t) => !gone && setCheck({ state: "ok", target: t }))
        .catch((e: unknown) => !gone && setCheck({ state: "error", message: errorMessage(e) }));
    }, 300);
    return () => {
      gone = true;
      window.clearTimeout(timer);
    };
  }, [target]);

  const pick = async () => {
    const picked = await dialogs.pickFolder("Oyunun kurulacağı klasörü seç");
    if (!picked) return;
    const named = picked.replace(/[\\/]+$/, "").toLowerCase().endsWith(`\\${setup.suggestedName.toLowerCase()}`);
    setTarget(named ? picked : joinPath(picked, setup.suggestedName));
  };

  const verify = async () => {
    if (verifying) return;
    setVerifying(true);
    setReport(null);
    try {
      setReport(await ipc.torrents.verifySetup(item.id));
    } catch (e) {
      notify({ tone: "error", title: "Doğrulama yapılamadı", message: errorMessage(e) });
    } finally {
      setVerifying(false);
    }
  };

  const start = async () => {
    if (check.state !== "ok" || starting) return;
    setStarting(true);
    try {
      const progress = await ipc.torrents.installStart(item.id, check.target.path, mode);
      useTorrents.setState({ install: progress });
    } catch (e) {
      if (e instanceof IpcCallError && e.kind === "elevationCancelled") {
        notify({ tone: "info", title: "Yönetici izni verilmedi", message: "Kurulum başlatılmadı; hiçbir şey çalışmadı." });
      } else {
        notify({ tone: "error", title: "Kurulum başlatılamadı", message: errorMessage(e) });
      }
    } finally {
      setStarting(false);
    }
  };

  const badReport = report !== null && (report.corrupt > 0 || report.missing > 0 || report.rejected > 0);

  return (
    <>
      <DialogBody className="space-y-5">
        <p className="flex min-w-0 items-center gap-2 text-[12px] text-muted-foreground">
          <PackageOpen className="size-4 shrink-0 text-brand" aria-hidden />
          <span className="numeric truncate select-text" title={setup.relativePath}>
            {setup.relativePath}
          </span>
          <span className="numeric ml-auto shrink-0 text-faint">{formatSize(item.totalBytes)}</span>
        </p>

        <div>
          <div className="flex items-end gap-2">
            <Field id="install-target" label="Kurulum klasörü" className="min-w-0 flex-1">
              <Input
                id="install-target"
                value={target}
                onChange={(e) => setTarget(e.target.value)}
                placeholder="D:\Oyunlar\Oyun"
                spellCheck={false}
                autoComplete="off"
                className="numeric"
              />
            </Field>
            <Button onClick={() => void pick()}>
              <FolderSearch />
              Seç
            </Button>
          </div>
          <TargetLine check={check} need={item.totalBytes} />
        </div>

        <div>
          <p className="mb-2 text-[12px] text-muted-foreground">Kurulum modu</p>
          <Segmented label="Kurulum modu" options={MODES} value={mode} onChange={setMode} />
          {mode === "standard" ? (
            <p className="mt-2 text-[12px] leading-relaxed text-muted-foreground">
              Kurulum sihirbazı açılır; klasör ve kısayol ayarı buradan gelir (<span className="numeric">/DIR /NOICONS</span>), diğer adımları sen onaylarsın.
            </p>
          ) : (
            <p className="mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-warning">
              <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
              <span>
                Deneysel: sihirbaz adımları atlanır, yalnızca ilerleme penceresi görünür (<span className="numeric">/SILENT /NORESTART</span>). Bazı repack'ler bellek sınırı
                (ör. 2 GB RAM seçeneği) ya da bir hata penceresi için yine de seni bekleyebilir; dil ve bileşen seçimleri varsayılan kalır.
              </span>
            </p>
          )}
        </div>

        {setup.hasMd5 ? (
          <VerifySection completedId={item.id} verifying={verifying} report={report} onVerify={() => void verify()} />
        ) : (
          <p className="text-[12px] text-faint">Bu indirmede MD5 listesi yok; dosyalar doğrulanamıyor.</p>
        )}

        <p className="flex items-start gap-2 border-t border-hairline pt-4 text-[12px] leading-relaxed text-muted-foreground">
          <ShieldCheck className="mt-px size-4 shrink-0" aria-hidden />
          setup.exe yalnızca «Kurulumu Başlat»a bastığında çalışır. Windows yönetici izni isteyebilir; reddedersen hiçbir şey çalışmaz.
        </p>
      </DialogBody>
      <DialogFooter className="justify-end">
        <Button variant="ghost" onClick={onClose} disabled={starting}>
          Vazgeç
        </Button>
        <Button variant="primary" onClick={() => void start()} disabled={check.state !== "ok" || starting || verifying}>
          {starting ? <VantaLoader size={16} tone="mono" /> : <PackageOpen />}
          {badReport ? "Yine de kur" : "Kurulumu Başlat"}
        </Button>
      </DialogFooter>
    </>
  );
}

function TargetLine({ check, need }: { check: TargetCheck; need: number }) {
  if (check.state === "idle") return <p className="mt-2 text-[12px] text-faint">Bir klasör yaz ya da seç; sürücü kökü ve sistem klasörleri kabul edilmez.</p>;
  if (check.state === "checking")
    return (
      <p className="mt-2 flex items-center gap-2 text-[12px] text-muted-foreground">
        <VantaLoader size={12} /> Denetleniyor…
      </p>
    );
  if (check.state === "error")
    return (
      <p className="mt-2 flex items-start gap-1.5 text-[12px] text-destructive">
        <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
        {check.message}
      </p>
    );
  const free = check.target.freeBytes;
  const tight = free !== null && free < need;
  return (
    <p className={cn("numeric mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-[12px]", tight ? "text-warning" : "text-muted-foreground")}>
      <span>Boş alan: {free === null ? "bilinmiyor" : formatSize(free)}</span>
      <span className="text-faint">{check.target.exists ? "Klasör var; içine kurulur" : "Yeni klasör açılır"}</span>
      {tight ? <span>Yer az: kurulum genelde indirmeden ({formatSize(need)}) büyüktür</span> : null}
    </p>
  );
}

function VerifySection({ completedId, verifying, report, onVerify }: { completedId: number; verifying: boolean; report: VerifyReport | null; onVerify: () => void }) {
  const progress = useTorrents((s) => (s.verify?.completedId === completedId ? s.verify : null));
  const ratio = progress && progress.bytesTotal > 0 ? progress.bytesDone / progress.bytesTotal : 0;
  return (
    <div className="relative rounded-xl border border-card-border px-4 py-3.5">
      <ScanBeam active={verifying} />
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-medium text-foreground">Dosyaları Doğrula (MD5)</p>
          <p className="mt-0.5 text-[12px] text-muted-foreground">İsteğe bağlı. Yalnızca okunur; repack'in kendi MD5 listesiyle karşılaştırılır.</p>
        </div>
        <Button size="sm" onClick={onVerify} disabled={verifying}>
          {verifying ? <VantaLoader size={14} value={ratio} /> : <ShieldCheck />}
          {verifying ? "Doğrulanıyor" : report ? "Yeniden doğrula" : "Doğrula"}
        </Button>
      </div>
      {verifying && progress ? (
        <p className="numeric mt-3 flex min-w-0 items-center gap-3 text-[12px] text-muted-foreground">
          <span className="shrink-0 text-foreground">%{Math.floor(ratio * 100)}</span>
          <span className="shrink-0">
            {progress.filesDone}/{progress.filesTotal} dosya · {formatSize(progress.bytesDone)} / {formatSize(progress.bytesTotal)}
          </span>
          <span className="min-w-0 truncate text-faint" title={progress.current}>
            {progress.current}
          </span>
        </p>
      ) : null}
      {report && !verifying ? <VerifyResult report={report} /> : null}
    </div>
  );
}

function VerifyResult({ report }: { report: VerifyReport }) {
  if (report.noManifest) return <p className="mt-3 text-[12px] text-warning">MD5 listesi okunamadı; doğrulama yapılmadı.</p>;
  const clean = report.corrupt === 0 && report.missing === 0 && report.rejected === 0;
  return (
    <div className="mt-3">
      <dl className="numeric flex flex-wrap gap-2 text-[12px]">
        <Count label="Sağlam" value={report.ok} />
        <Count label="Bozuk" value={report.corrupt} bad />
        <Count label="Eksik" value={report.missing} bad />
        {report.rejected > 0 ? <Count label="Reddedilen yol" value={report.rejected} bad /> : null}
      </dl>
      {clean ? (
        <p className="mt-2 text-[12px] text-muted-foreground">Bütün dosyalar listedeki MD5 değerleriyle eşleşiyor.</p>
      ) : (
        <div className="mt-2 text-[12px] text-warning">
          <p>Bozuk ya da eksik dosyalarla kurulum hata verebilir. İndirmeyi yeniden denetlemek için torrent'i tekrar ekleyebilirsin.</p>
          {report.problems.length > 0 ? (
            <ul className="numeric mt-1.5 max-h-24 overflow-y-auto text-faint select-text">
              {report.problems.slice(0, 12).map((p) => (
                <li key={p} className="truncate" title={p}>
                  {p}
                </li>
              ))}
            </ul>
          ) : null}
        </div>
      )}
    </div>
  );
}

function Count({ label, value, bad = false }: { label: string; value: number; bad?: boolean }) {
  return (
    <div
      className={cn(
        "inline-flex h-6 items-center gap-1.5 rounded-md border px-2",
        bad && value > 0 ? "border-warning/40 bg-warning/10 text-warning" : "border-card-border bg-elevated text-muted-foreground",
      )}
    >
      <dt className="font-sans">{label}</dt>
      <dd className="font-medium text-foreground">{value}</dd>
    </div>
  );
}

// ── While setup.exe runs ──────────────────────────────────────────────────

function Stat({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="min-w-0">
      <p className="text-[12px] text-faint">{label}</p>
      <p className="numeric mt-1 truncate text-[15px] leading-none font-medium text-foreground">{children}</p>
    </div>
  );
}

function elapsed(since: number): string {
  const secs = Math.max(0, Math.floor(Date.now() / 1000 - since));
  const m = Math.floor(secs / 60);
  return m > 0 ? `${m} dk ${secs % 60} sn` : `${secs} sn`;
}

function RunningView({ install, onClose }: { install: InstallProgress; onClose: () => void }) {
  return (
    <>
      <DialogBody>
        <div className="relative rounded-xl border border-card-border px-5 py-4">
          <ScanBeam active />
          <div className="flex items-center gap-4">
            <VantaLoader size={36} label="Kurulum sürüyor" />
            <div className="min-w-0">
              <p className="text-[14px] font-medium text-foreground">Kurulum sihirbazı açık</p>
              <p className="mt-0.5 text-[12px] text-muted-foreground">Adımları onun penceresinde tamamla; kapandığında burada sonuç görünür.</p>
            </div>
          </div>
          <div className="mt-4 grid grid-cols-3 gap-4">
            <Stat label="Yazılan">{formatSize(install.writtenBytes)}</Stat>
            <Stat label="Süre">{elapsed(install.startedAt)}</Stat>
            <Stat label="İşlem">{install.elevated ? "Yönetici (UAC)" : install.pid !== null ? `setup.exe · ${install.pid}` : "setup.exe"}</Stat>
          </div>
          <p className="numeric mt-4 truncate text-[12px] text-faint select-text" title={install.target}>
            {install.target}
          </p>
        </div>
      </DialogBody>
      <DialogFooter className="justify-end">
        <Button onClick={onClose}>Kapat · kurulum sürer</Button>
      </DialogFooter>
    </>
  );
}

// ── After: add to library, free the setup files ──────────────────────────

function FinishedView({ item, install, onClose }: { item: CompletedDownload; install: InstallProgress; onClose: () => void }) {
  const [confirmClean, setConfirmClean] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const empty = install.writtenBytes === 0;

  const addToLibrary = () => {
    onClose();
    requestScan(install.target);
  };

  const clean = async () => {
    if (cleaning) return;
    setCleaning(true);
    try {
      const freed = await ipc.torrents.removeCompleted(item.id, true);
      notify({ tone: "success", title: `Kurulum dosyaları silindi · ${formatSize(freed)} yer açıldı`, message: "Kurulu oyuna dokunulmadı." });
      onClose();
    } catch (e) {
      notify({ tone: "error", title: "Kurulum dosyaları silinemedi", message: errorMessage(e) });
      setCleaning(false);
    }
  };

  const retry = () => useTorrents.setState({ install: null });

  return (
    <>
      <DialogBody className="space-y-4">
        <div className="rounded-xl border border-card-border px-5 py-4">
          <p className="text-[14px] font-medium text-foreground">Kurulum penceresi kapandı</p>
          <p className="numeric mt-1 text-[12px] text-muted-foreground">
            {formatSize(install.writtenBytes)} yazıldı · {install.target}
          </p>
          {empty ? (
            <p className="mt-2 flex items-start gap-1.5 text-[12px] text-warning">
              <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
              Hedef klasöre bir şey yazılmadı; kurulum iptal edilmiş ya da başka bir klasöre yapılmış olabilir.
            </p>
          ) : (
            <p className="mt-2 text-[12px] text-muted-foreground">Kütüphaneye eklerken klasör taranır, oyunun .exe'si önerilir ve kapak görselleri getirilir.</p>
          )}
        </div>
        {confirmClean ? (
          <div className="rounded-xl border border-warning/40 bg-warning/10 px-5 py-4 text-[13px] leading-relaxed text-foreground">
            İndirme klasöründeki kurulum dosyaları (<span className="numeric">{item.fileCount}</span> dosya,{" "}
            <span className="numeric">{formatSize(item.totalBytes)}</span>) silinecek ve indirme listeden çıkacak. Kurulu oyun (
            <span className="numeric">{install.target}</span>) yerinde kalır. Geri alınamaz.
          </div>
        ) : null}
      </DialogBody>
      <DialogFooter className="flex-wrap justify-end">
        {confirmClean ? (
          <>
            <Button variant="ghost" onClick={() => setConfirmClean(false)} disabled={cleaning}>
              Geri
            </Button>
            <Button variant="primary" onClick={() => void clean()} disabled={cleaning}>
              {cleaning ? <VantaLoader size={16} tone="mono" /> : <Trash2 />}
              Evet, kurulum dosyalarını sil
            </Button>
          </>
        ) : (
          <>
            <Button variant="ghost" className="mr-auto" onClick={retry}>
              <RotateCcw />
              Yeniden kur
            </Button>
            <Button onClick={() => void ipc.torrents.openCompletedFolder(item.id).catch(() => {})} aria-label="İndirme klasörünü aç" size="icon" title="İndirme klasörünü aç">
              <FolderOpen />
            </Button>
            <Button onClick={() => setConfirmClean(true)} disabled={!item.present}>
              <Trash2 />
              Kurulum Dosyalarını Temizle ({formatSize(item.totalBytes)} yer aç)
            </Button>
            <Button variant="primary" onClick={addToLibrary} disabled={empty}>
              <LibraryBig />
              Kütüphaneye Ekle
            </Button>
          </>
        )}
      </DialogFooter>
    </>
  );
}
