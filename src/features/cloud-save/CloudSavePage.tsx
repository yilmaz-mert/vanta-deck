import { CloudUpload, History, KeyRound, Workflow } from "lucide-react";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/ui/empty-state";
import { PageHeader } from "@/components/ui/page-header";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { StatusDot } from "@/components/ui/status-dot";

const STEPS: ReadonlyArray<{ title: string; detail: string }> = [
  { title: "Kayıt konumunu bul", detail: "Her oyunun kayıt klasörü PCGamingWiki manifestinden çözülür." },
  { title: "Değişikliği tespit et", detail: "Dosyaların SHA-256 özeti alınır; değişmeyen kayıtlar yeniden yüklenmez." },
  { title: "Sıkıştır ve yükle", detail: "Kayıt zstd ile sıkıştırılıp Google Drive'daki uygulama klasörüne yüklenir." },
  { title: "Sürümleri koru", detail: "Oyun başına son 5 snapshot saklanır; daha eskileri silinir." },
];

/** Step 3 fills this: Google Drive OAuth, manifest lookup, snapshots. The chrome is final. */
export function CloudSavePage() {
  return (
    <>
      <PageHeader
        title="Cloud Save"
        description="Oyun kayıtlarını Google Drive'a sürümlü ve sıkıştırılmış olarak yedekler."
        actions={
          <>
            <span className="text-[12px] text-faint">Adım 3'te etkinleşir</span>
            <Button variant="primary" disabled>
              <CloudUpload />
              Google Drive'ı bağla
            </Button>
          </>
        }
      />

      <div className="mt-7 grid grid-cols-12 gap-3">
        <Panel className="col-span-12 @4xl:col-span-7">
          <PanelHeader icon={Workflow} title="Yedekleme nasıl çalışacak" />
          <ol className="flex flex-col gap-4 px-5 pt-2 pb-5">
            {STEPS.map((step, i) => (
              <li key={step.title} className="flex gap-3.5">
                <span className="numeric grid size-6 shrink-0 place-items-center rounded-md border border-hairline bg-elevated text-[12px] text-muted-foreground">
                  {i + 1}
                </span>
                <div className="min-w-0 pt-0.5">
                  <p className="text-[13px] font-medium text-foreground">{step.title}</p>
                  <p className="mt-0.5 text-[13px] leading-relaxed text-muted-foreground">{step.detail}</p>
                </div>
              </li>
            ))}
          </ol>
        </Panel>

        <Panel className="col-span-12 @4xl:col-span-5">
          <PanelHeader
            icon={KeyRound}
            title="Bağlantı"
            aside={
              <span className="flex items-center gap-2 text-[12px] text-muted-foreground">
                <StatusDot tone="idle" />
                Bağlı değil
              </span>
            }
          />
          <p className="px-5 pt-2 text-[13px] leading-relaxed text-muted-foreground">
            Google hesabını bağladığında erişim anahtarı Windows Credential Manager'da saklanır. Uygulama dosyalarına ya da
            ayarlara yazılmaz.
          </p>
          <dl className="mt-auto grid grid-cols-2 gap-x-6 gap-y-3 px-5 pt-5 pb-5">
            <div>
              <dt className="text-[12px] text-faint">Hesap</dt>
              <dd className="mt-1 text-[13px] text-muted-foreground">—</dd>
            </div>
            <div>
              <dt className="text-[12px] text-faint">Son eşitleme</dt>
              <dd className="mt-1 text-[13px] text-muted-foreground">—</dd>
            </div>
          </dl>
        </Panel>
      </div>

      <EmptyState
        className="mt-3"
        icon={History}
        title="Henüz yedek yok"
        description="Bağlantı kurulduktan sonra her oyunun son 5 kaydı burada listelenir ve istediğin sürüme tek tıkla dönebilirsin."
      />
    </>
  );
}
