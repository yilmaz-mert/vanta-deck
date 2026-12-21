# Vanta Deck — Geliştirme Kuralları

Windows-only Tauri v2 masaüstü uygulaması. Mimari, yol haritası ve tasarım tokenları: **`docs/ARCHITECTURE.md`** — her yeni modül/komut/izin ondan önce okunur ve onunla uyumlu olmalıdır; mimariyi değiştiren karar orada güncellenir. Tasarım işinden (ekran, bileşen, renk, hareket, laboratuvar) önce **`docs/DESIGN.md`** okunur.

## Stack
- **Backend:** Rust (edition 2024), Tauri **v2** (v3 alpha kullanma), `tokio`, `serde`, `thiserror`, `tracing`.
- **Frontend:** React 19, TypeScript strict, Vite, Tailwind CSS v4, `lucide-react`, `framer-motion`, `zustand`, `cmdk`, shadcn/ui kalıbı (`cva` + `cn`).
- **Paket yöneticisi:** yalnızca `pnpm` (npm/yarn lock dosyası oluşturma).

## Komutlar
```sh
pnpm tauri dev                 # uygulamayı geliştirme modunda aç
pnpm dev:inspect               # aynısı + WebView2 hata ayıklama portu (127.0.0.1:9222)
pnpm build                     # tsc -b + vite build
pnpm typecheck                 # yalnızca TS kontrolü
cd src-tauri && cargo check --workspace --all-targets
cd src-tauri && cargo test --workspace
cd src-tauri && cargo clippy --workspace --all-targets
```
`pnpm tauri …` doğrudan CLI değil `scripts/tauri.mjs` sarmalayıcısıdır: Windows'ta MSVC ortamı yoksa x64 C++ araç seti tam olan VS kurulumunun `vcvars64.bat`'ını yükler (bu makinede VS Community 2026'nın C++ araç seti eksik; çıplak `cargo` `LNK1104: msvcrt.lib` verir). Çıplak `cargo` komutlarını "x64 Native Tools Command Prompt" (BuildTools 2026) içinden çalıştır.

**Yayın (Adım 16.1):** sürüm yalnızca `src-tauri/Cargo.toml` + `package.json`'da yükseltilir (`tauri.conf.json` sürüm taşımaz); `v<sürüm>` etiketi push'lanınca `.github/workflows/release.yml` imzalı kurucuyla **taslak** yayın açar, yayımlamak kullanıcının işidir. Etiketi ajan kullanıcının onayı olmadan push'lamaz; imza anahtarını hiçbir zaman istemez ya da okumaz. Ayrıntı: `docs/ARCHITECTURE.md` §3.5.13.

Uygulama **tek örnektir** (kimlik = `identifier`): kurulu Vanta Deck açıkken `pnpm tauri dev` yeni pencere açmaz, açık olanı öne getirip kapanır; önce tepsiden çık.

`pnpm dev:inspect` (`scripts/dev-inspect.mjs`) yalnızca geliştirme içindir: portu yalnızca bu betik açar, uygulama kodu ve release asla. Chromium portu `127.0.0.1`'de dinler; `--remote-debugging-address` eklenmez. Port açıkken bilgisayardaki her program uygulamayı yönetebilir: iş bitince kapatılır. Ajan bu porttan yalnızca okur (görüntü, yerleşim ölçümü, konsol); tıklamadan ya da yazmadan önce sorar, kullanıcının çalışan uygulamasını kapatmaz.

**Taze klonlamada** (ve `src-tauri/sidecars/arc-unpack.lock.json` değiştiğinde) `cargo check` / `cargo test` / `cargo clippy` öncesi **`pnpm sidecar:fetch`** çalıştırılmalıdır: `build.rs` sidecar'ın SHA-256'sını kilit dosyasından derlemeye gömer ve `src-tauri/binaries/arc-unpack-vanta-x86_64-pc-windows-msvc.exe` yoksa ya da hash'i uyuşmuyorsa **derleme** (`cargo check` dahil) hata verir. İkili git-ignore'dur, commit edilmez; `pnpm tauri …` sarmalayıcısı eksikse kendisi çeker, çıplak `cargo` çekmez. `vanta-dpi-service` ve `vanta-hw-service` ikililerini de aynı klasöre `pnpm tauri dev|build` derler (`scripts/build-service.mjs`); çıplak `cargo` onlarsız da derler, o zaman o servis kurulamaz (`dpi.serviceFileMissing`, `hardware.serviceFileMissing`).

Bir değişiklik "bitti" sayılmadan önce `pnpm build`, `cargo check`, `cargo test` ve `cargo clippy` hatasız geçmelidir.
`pnpm test`, Node'un yerleşik runner'ıyla saf mantığı sınar (`scripts/*.test.mjs`); sınanacak mantık Tauri/React import etmeyen `.ts` dosyalarında tutulur (ör. `src/lib/install-progress.ts`, `src/features/torrent/install-options.ts`).

## Klasör yapısı
- `src-tauri/src/core/` — ortak yapı taşları (`error`, `event_bus`, `busy`, `db`, `secrets`, `shell`, `tray`, `elevate`, `sidecar`, `service_status`…). Modüllere bağımlı olamaz.
  - `core/sidecar.rs`: çalıştırılan her dış ikili `LockedBinary` ile açılır (SHA-256 + boyut, başlatma onaylanana dek kilitli). Modül kendi doğrulamasını yazmaz.
  - `core/folder_move.rs`: oyun dosyası taşıyan tek kod (kopyala → doğrula → kaydı değiştir → sil); `library::mover` ve `torrent` kendi kapılarını koyup onu çağırır.
  - `core/folder_remove.rs`: klasörü kalıcı silen tek kod (bağlantıya girmez, onu silmez); `library::uninstall` ve `torrent`'in `remove_partial`'ı kendi kapılarını koyup onu çağırır. Bir klasöre ihtiyaç duyan modül bunu `init`'te `HeldFolders::watch` (`core/held_folders.rs`) ile bildirir. Inno kaydı ve kaldırıcısı yalnızca `core/inno.rs`'ten okunur; kayıt defterindeki kaldırma komutu çalıştırılmaz. Geliştirirken gerçek oyun silinmez, gerçek kaldırıcı çalıştırılmaz. Ayrıntı: `docs/ARCHITECTURE.md` §3.5.1c.
  - `core/main_sleep.rs` (0.2.4): `main` tepside 20 dk boşta kalınca ya da oyun açılınca kapanır, ilk `show_main` onu yeniden kurar; `--tray`'de hiç kurulmaz. Pencere her an olmayabilir: `main`'e olay yalnızca `shell::emit_to_main` ile gider, arka planda olması gereken iş `main`'in JS'ine konmaz. Kapanmadan önce sayfaya sorulur (`vanta://may-sleep`); kullanıcının ortasında olduğu yeni bir şey (diyalog dışı) `app/deep-sleep.ts`'in `busyHere`'ına eklenir. Yeni bir arka plan bildirimi ekleyen modül olayını `init`'te `away_log::keep` ile bildirir (`core/away_log.rs`) ve bildirimini kuran işlevi `deep-sleep.ts`'in `noticesOf`'una ekler: uyurken olan kaybolmaz. Ayrıntı: `docs/ARCHITECTURE.md` §3.2.
  - `core/service_status.rs`: Faz 3 bileşenlerinin (DPI, fan) tek durum tipi `ServiceStatus`; menü, sayfa, tepsi ve otomasyon yenisini icat etmez.
  - `core/win_service.rs` + `core/setup_files.rs`: servis bulma/başlatma/durdurma, SID denetimi ve SDDL'ler; kurulum dosyalarının hash kilidi ve geçici klasörü. İki servis de bunları kullanır; haklar (`LCRPWPLO`, asla `DC`, `SD`, `WD`, `WO`) yalnızca burada yazılır.
  - `core/logging.rs` + `core/redact.rs` (Adım 16 F5): tracing'i tek kuran yer; günlük dosyası `%LOCALAPPDATA%\<kimlik>\logs` (7 gün, 20 MB, günde 4 MB'tan sonra yalnızca WARN+). Dosya hamdır, dışarı yalnızca `redact_line`'dan geçmiş satır gider; yeni bir log alanı token/sır taşımaz, ad ve yol taşıyorsa anahtarı `redact`'in listesindeki adlardan biri olur. Ayrıntı: `docs/ARCHITECTURE.md` §3.2.
- `src-tauri/src/modules/<domain>/` — `mod.rs` (küçük interface) + `commands.rs` (ince) + iç dosyalar. Örnek: `library/` (`service.rs` davranış, `repo.rs` SQL, saf `scanner`/`tracker` mantığı testli).
- `arc-unpack-vanta` (sessiz kurulum motoru, `modules/torrent/{sidecar,engine,install_run}.rs`): ayrı süreç; `sidecars/arc-unpack.lock.json` ikilinin URL + SHA-256 + boyutunu sabitler, ikili `FILE_SHARE_READ` ile yalnızca okuma için açılıp hash'i doğrulanarak **kilitli** çalıştırılır (uyuşmazlık = `AppError::Integrity`, UAC yok). İlerleme/sonuç çalışma klasöründeki `events.jsonl` ile gelir, iptal `cancel` dosyasıyla; yükseltilmiş yolda `VANTA_PARENT_PID` ortam değişkeni betiğe `--parent-pid` + `--parent-start-time` eklettirir, böylece Vanta ölünce motor sonlanır ve yeniden kullanılan pid onun yerine geçemez. `remove_partial` yalnızca taze/boş klasörde başlamış çalışmanın hedefinde çalışır; bağlantıları izlemez. Kaynak: `JoeyKhd/arc-unpacker` (MIT / Apache-2.0) fork'u; lisans atfı korunur. Ayrıntı: `docs/ARCHITECTURE.md` §3.5.3 (Adım 4.6c).
- `modules/network/` (Adım 8.1): Windows 11'in kendi DoH istemcisi, sürücü ve servis yok. Okuma yönetici istemez; değişiklik yalnızca `core::elevate::run_elevated_script` ile, tek UAC onayında, sabit metin + ayrıştırılmış değerden (u32 indeks, `IpAddr`, biçimi denetlenmiş GUID, `model::doh_template`) kurulan betikle yapılır. Betiğe denetlenmemiş metin ekleme. Önceki durum değişiklikten önce yazılır; sonuç Windows'tan geri okunur. `EnableAutoDoh` yazılmaz. Ayrıntı: `docs/ARCHITECTURE.md` §3.5.8.
- Oyun Kataloğu'nun (eski adıyla Repack Oyunlar) tek kaynağı `modules/catalog`'tur (kullanıcının eklediği Hydra biçimli JSON kataloglar; frontend `features/catalog`, sayfa/sekme kimliği `catalog`). Magnet ve bağlantılar Rust'ta kalır, webview yalnızca kimlik gönderir. Eski RSS modülü (`feeds`) Adım 5.3'te kaldırıldı, geri eklenmez. Kaldırılan bir özelliğin `$APPDATA` klasörü `core/retired.rs` listesine eklenir. Ayrıntı: `docs/ARCHITECTURE.md` §3.5.7.
- `src-tauri/crates/vanta-dpi-service/` (Adım 8.2a): DPI motoru ve `VantaDeckDpi` servisi, ayrı workspace üyesi. WinDivert yalnızca bu pakette, yalnızca `divert.rs`'te ve dinamik bağlı; `vanta-deck` paketine `windivert` eklenmez. Mantık kütüphanede sürücüsüz sınanır; anlaşılmayan paket olduğu gibi geri gönderilir; `exclude` her katmanı ezer. Servisi kurmak, `--console` ile çalıştırmak ya da sürücü yüklemek geliştiricinin gerçek ağını değiştirir: yalnızca kullanıcı isterse. `vanta-deck` pakete yalnızca kütüphane olarak bağlanır (`default-features = false`). `no_answer` öğrenmesi iki ayrı kaynak portu + aynı sürede başka siteden `ServerHello` ister; gevşetme. Ayrıntı: `docs/ARCHITECTURE.md` §3.5.9.
- `modules/network/dpi/` (Adım 8.2b): servisin kurulumu ve denetimi. Programlar yalnızca `%ProgramFiles%\Vanta Deck\dpi\` (yönetici yazar), JSON'lar `%ProgramData%\Vanta Deck\dpi\` (kuran kullanıcı yazar, çalıştıramaz). UAC yalnızca kur/onar/kaldır ve "Windows açılışında başlat"; başlat/durdur kurulumda `sc sdset` ile verilen `LCRPWPLO` hakkıyla (asla `DC`, `SD`, `WD`, `WO`). Betiğe yalnızca base64, hex, denetlenmiş SID ve sabit kelime girer. `WinDivert` sürücüsü paylaşılır: `sc delete WinDivert` yok, `stop` yalnızca bizim kopyamızsa ve kimse kullanmıyorsa. Bilgisayara dokunan her şey `Machine` trait'inin arkasındadır; testler servis kurmaz, UAC göstermez, DNS'e dokunmaz. Otomasyon yalnızca `DomainEvent::NetworkDpiAutomation` ile konuşur, DPI için hazır kural eklenmez. Tepsinin tek ağ izni `network_service_status`; tepsinin otomasyon izinleri yalnızca oyun modunu okumak ve açıp kapamak (`automation_game_mode`, `automation_set_game_mode`, Adım 16.16): ayar, kural, servis, fan ya da DPI tepsiden değiştirilmez. Ayrıntı: `docs/ARCHITECTURE.md` §3.5.10.
- `src-tauri/crates/vanta-hw-service/` (Adım 9.1): `VantaDeckHw` servisi; workspace'te `unsafe` taşıyan iki paketten biri, yalnızca `pawnio/ffi.rs` ve `pipe/ffi.rs`'te, her blokta `// SAFETY:`. Öteki `src-tauri/crates/vanta-webview-memory/` (0.2.3): tek işlev (`set_low`), gizli `main`'e WebView2 bellek hedefi; yalnızca `core::shell` çağırır, yeni `unsafe` oraya da eklenmez. İlk fan yazmasından önce BIOS yedeği diske iner; yedek yazılamazsa fan devralınmaz. `--console` çalıştırmak, PawnIO kurmak ya da fan yazmacına yazmak gerçek donanıma dokunur: yalnızca kullanıcı isterse. `pnpm hw:probe` (yönetici terminali) salt okunurdur. `vanta-deck` pakete yalnızca kütüphane olarak bağlanır. Ayrıntı: `docs/ARCHITECTURE.md` §3.5.11.
- `modules/hardware/` (Adım 9.2): servisin kurulumu, canlı ölçüm, fan profilleri. Ölçüm yalnızca `tokio::sync::watch` ile akar ve yalnızca sayfa sorarken yapılır; `EventBus`'a girmez. Servissiz ölçüm (`driverless.rs`) çalışmaya devam etmelidir. Programlar `%ProgramFiles%\Vanta Deck\hardware\`, kullanıcının yazdığı tek dosya `%ProgramData%\Vanta Deck\hardware\config\config.json`; BIOS yedeğinin klasörü kullanıcıya kapalıdır. Kurulu PawnIO güncellenmez, kaldırılmaz. Bilgisayara dokunan her şey `Machine` trait'inin arkasındadır; testler servis kurmaz, PawnIO açmaz. Otomasyon yalnızca `DomainEvent::HardwareFanAutomation` ile konuşur ve servisi başlatmaz. "Windows açılışında başlat" varsayılan kapalıdır; doğrusu kayıt defteridir, veritabanına yazılmaz. İki servisin onarma, kaldırma ve açılış ayarı Ayarlar → Sistem Servisleri'ndedir (`components/ui/service-card.tsx`; bölümler `features/{hardware,network}/index.ts`'ten gelir), sayfalara geri taşınmaz. Kopyalanan tanı metnine kullanıcının verdiği ad, yol, SID ya da alan adı girmez. Sayfada (`features/hardware`) ölçümü yalnızca sayıyı gösteren küçük bileşen okur (`useLive`), kabuklar `telemetry` okumaz; kip ya da profil değişince hiçbir şey yer değiştirmez (0 px). Ayrıntı: `docs/ARCHITECTURE.md` §3.5.12.
- Oyun listesi okuyan her SQL `gone_at IS NULL` sorar: Steam'in kaldırdığı oyunun kaydı silinmez, kenara ayrılır (`library/presence.rs`, §3.5.1c).
- Şema değişikliği = `core/db.rs` `MIGRATIONS` dizisine yeni giriş; yayımlanmış migration düzenlenmez.
- `src-tauri/capabilities/<pencere>.json` — pencere başına bir capability dosyası (`main`, `tray-widget`, `splash`).
- Tepsi paneli (`tray-widget`) açılışta yoktur: ilk tıklamada ya da indirme/kurulum sürerken gizli kurulur, 30 dk gizli ve işsiz kalınca yok edilir (`core/tray.rs`). Panelin gösterdiği her durum açılırken **sorulur** (yalnızca olaya güvenilmez) ve `TrayWidget` hazır olmadan `tray_widget_ready` demez.
- `src/lib/tauri.ts` — tipli IPC seam'i. `src/app/` — uygulama geneli store'lar ve navigasyon metadatası. `src/components/ui/` — domain'siz primitive'ler. `src/features/<feature>/` — feature başına bileşen/hook/store.
- Ayarlar bir sayfa değil, modaldır: yalnızca `useUiStore.openSettings(sekme?)` ile açılır (`features/settings/SettingsDialog.tsx`). Yeni ayar = bölümünde `data-setting` + `settings-index.ts`'te arama satırı. Ayrıntı: `docs/ARCHITECTURE.md` §3.7.
- Palete komut eklemek: `registerCommandProvider` (`features/command-palette/commandRegistry.ts`); palet UI'ına dokunma.

## Rust kuralları
- `unwrap()`, `expect()`, `panic!` **yasak** (clippy `deny`). Hataları `?` ile yay. Testlerde de `Result` döndür.
- Hatalar `thiserror` ile `core::error::AppError` varyantı olarak tanımlanır; komutlar `AppResult<T>` döner. `String` hata tipi kullanma.
- Bir modül kardeş modülü **import etmez**; iletişim `DomainEvent` + `EventBus` üzerinden. Yüksek frekanslı telemetri (sıcaklık, RPM) `EventBus`'a girmez, son değer (`tokio::sync::watch`) kanalıyla akar. Kesilmemesi gereken uzun bir iş ekleyen modül bunu `init`'te `Busy::watch` ile bildirir (çıkış onayı ve otomatik uyku oradan okur).
- Dış bağımlılıklar (ağ, dosya sistemi, saat) modüle dışarıdan verilir; seam'i yalnızca gerçek ikinci adapter (ör. test fake'i) varsa aç.
- Bloklayan I/O komut handler'ında yapılmaz: `async` komut + `tokio` / `spawn_blocking`.
- Loglama `tracing` ile; `println!` yok. Log'a token, secret veya kişisel veri yazma.
- `unsafe` yasak (`forbid`). İstisnalar yalnızca `vanta-hw-service` ve `vanta-webview-memory` paketleridir (kendi lint'leri, her blokta `// SAFETY:`). Windows API ihtiyacı doğarsa önce kararı `docs/ARCHITECTURE.md`'ye yaz.

## IPC tip güvenliği
- `@tauri-apps/api` yalnızca `src/lib/tauri.ts` içinde import edilir. Feature'lar `ipc.*` / `appWindow.*` kullanır.
- Yeni komut = aynı değişiklikte: Rust komutu → `lib.rs` `generate_handler!` → `build.rs` `COMMANDS` → onu çağıran pencerenin `capabilities/<pencere>.json` dosyasına `allow-<komut-adı>` → `tauri.ts` `Commands` tablosu + tip aynası. Yeni `AppError` varyantı → `IpcErrorKind` aynası.
- Rust struct'ları `#[serde(rename_all = "camelCase")]`; TS tarafı birebir aynı alanlar. `any` yasak; dış veri `unknown` olarak alınıp daraltılır.

## React kuralları
- Uygulama geneli state `src/app/`'te, feature'a özgü state feature'ın kendi `zustand` store'unda; bileşenler **selector** ile dar dilim okur (`useStore(s => s.x)`), tüm store'u değil.
- Uzun listeler (kütüphane) sanallaştırılır; görseller sabit boyutlu ve `loading="lazy"`.
- Ağır feature'lar `React.lazy` ile bölünür; `useEffect` içinde veri çekiminde iptal/yarış korunur.
- Gereksiz `useMemo`/`useCallback` ekleme; ölçülmüş bir sorun yoksa sade kod.
- Animasyon yalnızca `transform`/`opacity`; `MotionConfig reducedMotion="user"` kökte kalır.
- Renk/yazı tipi için ham hex değil token utility'leri (`bg-surface`, `border-hairline`, `numeric`…). Sayısal telemetri her zaman `numeric` (JetBrains Mono + tabular-nums).
- İlerleme çubuğu yalnızca `components/ui/progress-bar.tsx`; boyut/hız/yüzde/kalan süre yalnızca `lib/format.ts` (dile göre ondalık); indirme sayıları yalnızca `lib/torrent-summary.ts` (`useDownloadSummary`).

## Güvenlik — pazarlık yok
- Gizli anahtar, client secret, token **asla** koda, config'e, `.env`'e veya store JSON'una gömülmez/commit edilmez.
  - Tek istisna (Adım 16.26): Vanta Deck'in Google **masaüstü** OAuth istemcisi. Yayın derlemesinde GitHub Repository secrets'tan (`VANTA_GOOGLE_CLIENT_ID`, `VANTA_GOOGLE_CLIENT_SECRET`) `option_env!` ile programa girer; depoya, log'a ve frontend'e girmez, ajan değerini istemez. Google masaüstü istemcisinin secret'ını gizli saymaz; koruma PKCE + `state` + `drive.file`'dır. Başka hiçbir anahtar bu yoldan gömülmez. Ayrıntı: `docs/ARCHITECTURE.md` §3.5.
- Kullanıcı kimlik bilgileri **Windows Credential Manager**'da tutulur; yalnızca Rust okur, frontend'e gönderilmez.
- UI süreci asla Admin yetkisi istemez. Sürekli ayrıcalıklı iş = Faz 3 servis/sidecar + Named Pipe; tek seferlik Windows ayarı = `run_elevated_script` (tek UAC onayı), yeni kullanım önce `docs/ARCHITECTURE.md`'de karara bağlanır.
- Capability'ler en az yetki: izin, onu kullanan özellikle birlikte ve gerekçesiyle eklenir. CSP gevşetmek bilinçli karardır.
