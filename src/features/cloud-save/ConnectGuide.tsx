import { ExternalLink, KeyRound, LogIn, ShieldCheck, X } from "lucide-react";
import { type FormEvent, useState } from "react";
import { useCloud } from "@/app/cloud";
import { notify } from "@/app/notices";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { Button } from "@/components/ui/button";
import { Field, Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { errorMessage, ipc } from "@/lib/tauri";

/** A real sequence: the user does these in this order in Google Cloud Console. */
const STEPS: ReadonlyArray<{ title: string; detail: string }> = [
  {
    title: "Bir Google Cloud projesi aç",
    detail: "console.cloud.google.com adresinde yeni bir proje oluştur ve APIs & Services → Library'den Google Drive API'yi etkinleştir.",
  },
  {
    title: "OAuth izin ekranını ayarla",
    detail:
      "Kullanıcı türü External olsun, kendi Google hesabını test kullanıcısı olarak ekle. Uygulama Testing durumunda kalırsa Google bağlantıyı 7 günde bir düşürür; kalıcı bağlantı için uygulamayı In production'a al.",
  },
  {
    title: "Masaüstü istemcisi oluştur",
    detail: "Credentials → Create credentials → OAuth client ID → Application type: Desktop app. Yönlendirme adresi girmen gerekmez.",
  },
  {
    title: "Bilgileri buraya yapıştır",
    detail: "Client ID ve Client Secret'ı yandaki forma gir. Tarayıcıda Google onay ekranı açılır; Drive iznini işaretleyip onayla.",
  },
];

export function ConnectGuide() {
  return (
    <div className="mt-7 grid grid-cols-12 gap-3">
      <Panel className="col-span-12 @4xl:col-span-7">
        <PanelHeader icon={KeyRound} title="Kendi Google istemcinle bağlan" />
        <p className="max-w-[64ch] px-5 pt-1 text-[13px] leading-relaxed text-muted-foreground">
          Vanta Deck ortak bir anahtar kullanmaz: yedekler senin Google Cloud projen üzerinden, yalnızca uygulamanın kendi
          oluşturduğu dosyalara erişen <span className="numeric text-foreground">drive.file</span> izniyle yazılır.
        </p>
        <ol className="flex flex-col gap-4 px-5 pt-4 pb-5">
          {STEPS.map((step, i) => (
            <li key={step.title} className="flex gap-3.5">
              <span className="numeric grid size-6 shrink-0 place-items-center rounded-md border border-hairline bg-elevated text-[12px] text-muted-foreground">
                {i + 1}
              </span>
              <div className="min-w-0 pt-0.5">
                <p className="text-[13px] font-medium text-foreground">{step.title}</p>
                <p className="mt-0.5 max-w-[68ch] text-[13px] leading-relaxed text-muted-foreground">{step.detail}</p>
              </div>
            </li>
          ))}
        </ol>
      </Panel>
      <ConnectForm />
    </div>
  );
}

function ConnectForm() {
  const status = useCloud((s) => s.status);
  const setStatus = useCloud((s) => s.setStatus);
  const [clientId, setClientId] = useState("");
  const [secret, setSecret] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const stored = status?.clientConfigured ?? false;
  const waiting = busy || (status?.connecting ?? false);

  const connect = async (useStored: boolean) => {
    setBusy(true);
    setError(null);
    try {
      const next = await ipc.cloud.connect(useStored ? "" : clientId, useStored ? "" : secret);
      setStatus(next);
      setClientId("");
      setSecret("");
      notify({ tone: "success", title: "Google Drive bağlandı", message: next.accountEmail ?? undefined });
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    void connect(false);
  };

  return (
    <Panel className="col-span-12 @4xl:col-span-5">
      <PanelHeader icon={ShieldCheck} title="Google Drive'ı bağla" />
      {waiting ? (
        <div className="flex flex-1 flex-col px-5 pt-2 pb-5" aria-live="polite">
          <div className="flex items-center gap-3 rounded-xl border border-hairline bg-canvas px-4 py-3.5">
            <VantaLoader size={16} className="shrink-0" />
            <div className="min-w-0">
              <p className="text-[13px] font-medium text-foreground">Tarayıcıda Google onayı bekleniyor</p>
              <p className="mt-0.5 text-[12px] leading-relaxed text-muted-foreground">
                Açılan sekmede hesabını seç ve izinleri onayla. 5 dakika içinde tamamlanmazsa bağlantı iptal edilir.
              </p>
            </div>
          </div>
          <Button className="mt-4 self-start" onClick={() => void ipc.cloud.cancelConnect().catch(() => {})}>
            <X />
            İptal et
          </Button>
        </div>
      ) : (
        <form onSubmit={submit} className="flex flex-1 flex-col gap-3 px-5 pt-2 pb-5">
          <Field id="cloud-client-id" label="Client ID">
            <Input
              id="cloud-client-id"
              autoComplete="off"
              spellCheck={false}
              value={clientId}
              onChange={(e) => setClientId(e.target.value)}
              placeholder="1234-abc.apps.googleusercontent.com"
              className="numeric"
            />
          </Field>
          <Field id="cloud-client-secret" label="Client Secret" error={error}>
            <Input
              id="cloud-client-secret"
              type="password"
              autoComplete="off"
              spellCheck={false}
              value={secret}
              onChange={(e) => setSecret(e.target.value)}
              placeholder="GOCSPX-…"
              aria-invalid={error ? true : undefined}
              aria-describedby={error ? "cloud-client-secret-error" : undefined}
              className="numeric"
            />
          </Field>
          <p className="text-[12px] leading-relaxed text-faint">
            İkisi de Windows Kimlik Bilgisi Yöneticisi'nde saklanır; erişim anahtarları gibi uygulama dosyalarına ya da
            arayüze hiç yazılmaz.
          </p>
          <div className="mt-auto flex flex-wrap items-center gap-2 pt-2">
            <Button type="submit" variant="primary" disabled={clientId.trim() === "" || secret.trim() === ""}>
              <ExternalLink />
              Tarayıcıda bağlan
            </Button>
            {stored ? (
              <Button onClick={() => void connect(true)}>
                <LogIn />
                Kayıtlı istemciyle bağlan
              </Button>
            ) : null}
          </div>
        </form>
      )}
    </Panel>
  );
}
