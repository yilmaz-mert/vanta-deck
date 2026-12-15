import {
  CircleAlert,
  CircleCheck,
  FileCheck,
  FolderOpen,
  FolderSearch,
  LibraryBig,
  Link2Off,
  MemoryStick,
  PackageMinus,
  PackageOpen,
  RotateCcw,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { requestScan } from "@/app/library";
import { notify } from "@/app/notices";
import { formatSize, useTorrents } from "@/app/torrents";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Dialog, DialogBody, DialogContent, DialogFooter } from "@/components/ui/dialog";
import { Field, Input } from "@/components/ui/input";
import { ScanBeam } from "@/components/ui/scan-beam";
import {
  type CompletedDownload,
  type ComponentAudit,
  dialogs,
  errorMessage,
  type InstallProgress,
  type InstallTarget,
  IpcCallError,
  ipc,
  type SetupInfo,
  type VerifyReport,
} from "@/lib/tauri";
import { cn } from "@/lib/utils";

/**
 * The repack installer assistant. Nothing runs until "Kurulumu Başlat":
 * Rust finds the download's own `setup.exe` by id, checks the install
 * folder and builds the Inno Setup arguments itself. The repack's own
 * wizard stays visible: its component page is the one reliable place to
 * untick DirectX / Visual C++, and Vanta audits the result afterwards.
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
  if (install) return <FinishedView item={item} install={install} onClose={onClose} />;
  return <SetupView item={item} setup={setup} onClose={onClose} />;
}

// ── Before: folder, wizard checklist, optional MD5 check ──────────────────────────────

type TargetCheck = { state: "idle" } | { state: "checking" } | { state: "ok"; target: InstallTarget } | { state: "error"; message: string };

const joinPath = (base: string, name: string) => `${base.replace(/[\\/]+$/, "")}\\${name}`;

function SetupView({ item, setup, onClose }: { item: CompletedDownload; setup: SetupInfo; onClose: () => void }) {
  const [target, setTarget] = useState("");
  const [check, setCheck] = useState<TargetCheck>({ state: "idle" });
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
      const progress = await ipc.torrents.installStart(item.id, check.target.path);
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

        <WizardChecklist />

        {setup.hasMd5 ? (
          <VerifySection
            completedId={item.id}
            title="Dosyaları Doğrula (MD5)"
            hint="İsteğe bağlı. Yalnızca okunur; repack'in kendi MD5 listesiyle karşılaştırılır."
            verifying={verifying}
            report={report}
            onVerify={() => void verify()}
          />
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

/** What to do in the repack's own wizard; Vanta cannot untick these for you. */
function WizardChecklist() {
  return (
    <div className="rounded-xl border border-card-border px-4 py-3.5">
      <p className="text-[13px] font-medium text-foreground">Kurulum sihirbazında</p>
      <ul className="mt-2.5 space-y-2 text-[12px] leading-relaxed text-muted-foreground">
        <ChecklistRow icon={<PackageMinus />}>
          Bileşen listesinde <span className="text-foreground">DirectX</span>, <span className="text-foreground">Visual C++</span> ve{" "}
          <span className="text-foreground">PhysX</span> işaretlerini kaldır; bunları Bakım Merkezi yönetir. Vanta kurulumdan sonra seçilenleri denetler.
        </ChecklistRow>
        <ChecklistRow icon={<Link2Off />}>
          Başlat menüsü ve masaüstü kısayolları kapalı gelir (<span className="numeric">/NOICONS /TASKS=""</span>).
        </ChecklistRow>
        <ChecklistRow icon={<MemoryStick />}>Bilgisayarında 8 GB'tan az RAM varsa «2 GB RAM sınırı» kutusunu işaretle.</ChecklistRow>
        <ChecklistRow icon={<FileCheck />}>Sonda açılan dosya kontrolünü (QuickSFV) kapatabilirsin; aynı MD5 kontrolünü Vanta burada yapar.</ChecklistRow>
      </ul>
    </div>
  );
}

function ChecklistRow({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <li className="flex items-start gap-2.5">
      <span className="mt-px shrink-0 text-faint [&_svg]:size-3.5" aria-hidden>
        {icon}
      </span>
      <span>{children}</span>
    </li>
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

function VerifySection({
  completedId,
  title,
  hint,
  verifying,
  report,
  onVerify,
}: {
  completedId: number;
  title: string;
  hint: string;
  verifying: boolean;
  report: VerifyReport | null;
  onVerify: () => void;
}) {
  const progress = useTorrents((s) => (s.verify?.completedId === completedId ? s.verify : null));
  const ratio = progress && progress.bytesTotal > 0 ? progress.bytesDone / progress.bytesTotal : 0;
  return (
    <div className="relative rounded-xl border border-card-border px-4 py-3.5">
      <ScanBeam active={verifying} />
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-medium text-foreground">{title}</p>
          <p className="mt-0.5 text-[12px] text-muted-foreground">{hint}</p>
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
          {install.redistRunning ? (
            <p className="mt-3 flex items-start gap-1.5 text-[12px] leading-relaxed text-warning">
              <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
              Bir redistributable kurulumu çalışıyor (DirectX / Visual C++). İstemiyorsan onun penceresinden iptal et.
            </p>
          ) : null}
          {install.fileCheckOpen ? (
            <p className="mt-3 flex items-start gap-1.5 text-[12px] leading-relaxed text-muted-foreground">
              <FileCheck className="mt-px size-3.5 shrink-0" aria-hidden />
              Dosya kontrolü (QuickSFV) açık. Kapatabilirsin; kurulum bitince aynı kontrolü burada yapabilirsin.
            </p>
          ) : null}
        </div>
      </DialogBody>
      <DialogFooter className="justify-end">
        <Button onClick={onClose}>Kapat · kurulum sürer</Button>
      </DialogFooter>
    </>
  );
}

// ── After: how it ended; add to library, verify, free the setup files ──

/** Inno Setup's documented exit codes, for a failed run. */
function failureText(code: number | null): string {
  switch (code) {
    case 1:
      return "Kurulum başlatılamadı.";
    case 3:
      return "Kurulum hazırlanırken ölümcül bir hata oluştu.";
    case 4:
      return "Kurulum sırasında ölümcül bir hata oluştu; çoğunlukla bozuk ya da eksik bir BIN dosyası veya yetersiz bellek (unarc).";
    case 7:
    case 8:
      return "Kurulumun ön denetimi devam etmeye izin vermedi.";
    default:
      return "Kurulum beklenmedik bir kodla kapandı.";
  }
}

function cancelText(code: number | null): string {
  if (code === 2) return "Sihirbazda iptal edildi; kurulum başlamadan kapandı.";
  if (code === 5) return "Kurulum sürerken iptal edildi.";
  return "Kurulum geri alındı; hedef klasörde kurulu bir oyun yok.";
}

const TITLES: Record<Exclude<InstallProgress["phase"], "running">, string> = {
  completed: "Kurulum tamamlandı",
  cancelled: "Kurulum iptal edildi",
  failed: "Kurulum hata verdi",
  uncertain: "Kurulum penceresi kapandı",
};

function FinishedView({ item, install, onClose }: { item: CompletedDownload; install: InstallProgress; onClose: () => void }) {
  const [confirmClean, setConfirmClean] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [report, setReport] = useState<VerifyReport | null>(null);
  const [verifying, setVerifying] = useState(false);
  const phase = install.phase === "running" ? "uncertain" : install.phase;
  const installed = phase === "completed" || phase === "uncertain";
  const empty = install.writtenBytes === 0;

  const addToLibrary = () => {
    onClose();
    requestScan(install.target);
  };

  const verify = async () => {
    if (verifying) return;
    setVerifying(true);
    setReport(null);
    try {
      setReport(await ipc.torrents.verifyInstalled(item.id));
    } catch (e) {
      notify({ tone: "error", title: "Doğrulama yapılamadı", message: errorMessage(e) });
    } finally {
      setVerifying(false);
    }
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
          <p className="flex items-center gap-2 text-[14px] font-medium text-foreground">
            {phase === "completed" ? <CircleCheck className="size-4 shrink-0 text-brand" aria-hidden /> : null}
            {phase === "failed" ? <CircleAlert className="size-4 shrink-0 text-destructive" aria-hidden /> : null}
            {TITLES[phase]}
            {install.exitCode !== null && phase !== "completed" ? (
              <span className="numeric ml-auto text-[12px] font-normal text-faint">çıkış kodu {install.exitCode}</span>
            ) : null}
          </p>
          <p className="numeric mt-1 truncate text-[12px] text-muted-foreground select-text" title={install.target}>
            {formatSize(install.writtenBytes)} yazıldı · {install.target}
          </p>
          {phase === "cancelled" ? (
            <p className="mt-2 text-[12px] leading-relaxed text-muted-foreground">
              {cancelText(install.exitCode)}
              {!empty ? " Hedef klasörde kalanları istersen elle silebilirsin." : ""}
            </p>
          ) : null}
          {phase === "failed" ? (
            <p className="mt-2 text-[12px] leading-relaxed text-warning">
              {failureText(install.exitCode)} İndirmeyi «Dosyaları Doğrula» ile denetleyip yeniden kurabilirsin.
            </p>
          ) : null}
          {phase === "uncertain" ? (
            <p className="mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-warning">
              <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
              Sonuç doğrulanamadı: klasöre dosya yazıldı ama kaldırma kaydı oluşmadı. Kurulum yarım kalmış olabilir.
            </p>
          ) : null}
          {phase === "completed" ? (
            <p className="mt-2 text-[12px] text-muted-foreground">Kütüphaneye eklerken klasör taranır, oyunun .exe'si önerilir ve kapak görselleri getirilir.</p>
          ) : null}
          {installed && install.components ? <ComponentLine audit={install.components} /> : null}
        </div>
        {installed && install.hasInstalledManifest ? (
          <VerifySection
            completedId={item.id}
            title="Kurulu Dosyaları Doğrula (MD5)"
            hint="Repack'in oyunla bıraktığı MD5 listesiyle karşılaştırılır (QuickSFV'nin yaptığı kontrol). Yalnızca okunur."
            verifying={verifying}
            report={report}
            onVerify={() => void verify()}
          />
        ) : null}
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
        ) : installed ? (
          <>
            <Button variant="ghost" className="mr-auto" onClick={retry} disabled={verifying}>
              <RotateCcw />
              Yeniden kur
            </Button>
            <Button onClick={() => void ipc.torrents.openCompletedFolder(item.id).catch(() => {})} aria-label="İndirme klasörünü aç" size="icon" title="İndirme klasörünü aç">
              <FolderOpen />
            </Button>
            <Button onClick={() => setConfirmClean(true)} disabled={!item.present || verifying}>
              <Trash2 />
              Kurulum Dosyalarını Temizle ({formatSize(item.totalBytes)} yer aç)
            </Button>
            <Button variant="primary" onClick={addToLibrary} disabled={empty || verifying}>
              <LibraryBig />
              Kütüphaneye Ekle
            </Button>
          </>
        ) : (
          <>
            <Button variant="ghost" className="mr-auto" onClick={onClose}>
              Kapat
            </Button>
            <Button variant="primary" onClick={retry}>
              <RotateCcw />
              Yeniden kur
            </Button>
          </>
        )}
      </DialogFooter>
    </>
  );
}

/** What the installer's uninstall record says about redistributables. */
function ComponentLine({ audit }: { audit: ComponentAudit }) {
  if (audit.redistSelected.length > 0) {
    return (
      <p className="mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-warning">
        <CircleAlert className="mt-px size-3.5 shrink-0" aria-hidden />
        <span>
          Redistributable bileşenleri seçili kurulmuş: <span className="numeric">{audit.redistSelected.join(", ")}</span>. Bir sonraki kurulumda bileşen listesinde
          işaretlerini kaldır.
        </span>
      </p>
    );
  }
  if (audit.deselected.length === 0 && audit.selected.length === 0) return null;
  return (
    <p className="mt-2 flex items-start gap-1.5 text-[12px] leading-relaxed text-muted-foreground">
      <CircleCheck className="mt-px size-3.5 shrink-0 text-brand" aria-hidden />
      <span>
        Redistributable kurulmadı.
        {audit.deselected.length > 0 ? (
          <>
            {" "}
            Atlanan bileşenler: <span className="numeric text-foreground">{audit.deselected.join(", ")}</span>
          </>
        ) : null}
      </span>
    </p>
  );
}
