# Vanta Deck — Mimari

> Bu dosya projenin anayasasıdır. Yeni bir modül, IPC komutu veya yetki eklemeden önce okunur; mimariyi değiştiren her karar burada güncellenir.

## 1. Vizyon

**Vanta Deck**, Windows için modüler bir **Power-User & Gaming Command Center**'dır: oyun kütüphanesi, bulut kayıt yedekleme, sistem bakımı ve donanım kontrolünü tek bir hızlı, klavye odaklı, koyu arayüzde toplar.

- **Hedef platform:** yalnızca Windows 10/11 x64 (WebView2).
- **Stack:** Tauri v2 (Rust) + React 19 + TypeScript (strict) + Vite + Tailwind CSS v4.
- **Öncelikler (sırasıyla):** güvenlik ve veri bütünlüğü → algılanan hız → modülerlik → görsel cila.

## 2. Yol Haritası

### Faz 1 — Aktif
| Alan | Kapsam |
|---|---|
| **App Shell** | Obsidian Bento layout + Mica materyali, özel başlık çubuğu, frameless pencere |
| **Local Oyun Kütüphanesi** (`modules/library`) | Disk/launcher tarama, SteamGridDB kapak/hero görselleri (yerel önbellek), oynama süresi takibi |
| **Cloud Save** (`modules/cloud_save`) | Google Drive yedekleme; save konumları PCGamingWiki manifest'inden; SHA-256 ile değişiklik tespiti, zstd sıkıştırma, oyun başına 5 snapshot rotasyonu; OAuth token'ları DPAPI / Windows Credential Manager'da |
| **Sistem Tepsisi Mini Widget** (`modules/tray`) | Tepsi ikonu + hızlı erişim paneli |
| **Komut Paleti** (`features/palette`) | `Ctrl+K`, `cmdk` tabanlı; modüller komutlarını kayıt ederek palete katılır |

### Faz 2 — Planlı
- Bağımlılık & Bakım Merkezi (runtime'lar, sürücüler, temizlik)
- Otomasyon Motoru (olay → eylem kuralları; Event Bus'ın doğal tüketicisi)
- `rqbit` tabanlı Torrent istemcisi
- Genel RSS / Atom / JSON Feed okuyucu & oyun yama takipçisi

### Faz 3 — Planlı
- Ayrıcalıklı **Windows Service** (yönetici işlemleri için tek giriş noktası)
- GoodbyeDPI / DNS motoru
- `LibreHardwareMonitorLib` tabanlı **C# sidecar** ile fan kontrolü ve donanım telemetrisi

## 3. Temel Mimari İlkeler

### 3.1 Yetki Ayrımı (Privilege Separation)
- Masaüstü UI süreci ve oyun başlatıcı **ASLA** yönetici (Admin) yetkisiyle çalışmaz. Manifest `asInvoker` kalır; UAC yükseltmesi istenmez.
- Yönetici yetkisi gerektiren her şey (Faz 3: DNS/DPI, fan kontrolü, servis kurulumu) ayrı bir **Windows Service** veya **sidecar** sürecinde yaşar.
- UI ↔ ayrıcalıklı süreç iletişimi yalnızca **Named Pipes** (veya eşdeğeri yerel RPC) üzerinden; pipe ACL'i yalnızca etkileşimli kullanıcının SID'ine izin verir. Protokol dar, sürümlü ve allow-list tabanlıdır: ayrıcalıklı taraf rastgele komut/yol kabul etmez.
- Tauri capability'leri (`src-tauri/capabilities/`) en az yetki ilkesiyle tutulur: bir izin, onu kullanan özellikle aynı değişiklikte eklenir. **Pencere başına bir dosya:** `main.json` (pencere kontrolleri; eklenti izinleri onları kullanan özellikle eklenir), `tray-widget.json` (yalnızca `core:default`). Yeni pencere = yeni capability dosyası; uygulamanın kendi `#[tauri::command]`'ları tüm pencerelere açıktır, eklenti izinleri değildir.

### 3.2 Modüler Çekirdek & Event Bus (Rust)
```
src-tauri/src/
├── lib.rs                # Sadece kablolama: plugin'ler, state, pencere olayı yönlendirme, generate_handler!
├── core/                 # Modüllerden bağımsız ortak yapı taşları
│   ├── error.rs          # AppError (thiserror) — IPC seam'inden geçen tek hata tipi
│   ├── event_bus.rs      # EventBus + DomainEvent (tokio broadcast)
│   ├── shell.rs          # main pencere yaşam döngüsü, Alt+Shift+V global kısayolu, pencere komutları
│   ├── tray.rs           # Tepsi ikonu + menü, tray-widget konumlama (DPI-aware) ve blur/yeniden açılma koruması
│   └── app_info.rs       # app_info + core_status (tanılama)
└── modules/              # Her domain izole bir klasör
    ├── library/          # mod.rs (interface) · commands.rs · iç dosyalar
    └── cloud_save/
```
- **Bağımlılık yönü:** `modules/* → core`. `core` hiçbir modülü bilmez; bir modül **asla** kardeş modülü import etmez.
- **Modüller arası iletişim yalnızca `DomainEvent` ile** (ör. `GameLaunched`, `GameExited`, `SaveSynced`). Örnek: `library` oyun kapanınca `GameExited` yayınlar; `cloud_save` buna abone olup yedeği tetikler — iki modül birbirinden habersizdir.
- **EventBus interface'i** (bkz. `event_bus.rs` başlık yorumu): `publish` bloklamaz ve hata vermez; abone yalnızca abone olduktan sonraki olayları görür; geride kalan abone bir kez `Lagged(n)` alır ve devam eder — abonelerin bunu loglayıp sürdürmesi zorunludur.
- **Event payload'ları küçük ve sahipli:** id'ler ve skaler değerler; tüm kayıt değil. Alıcı detay gerekiyorsa kendi verisinden okur.
- **Modül tasarımı — deep module:** her modülün `mod.rs`'i küçük bir interface sunar (birkaç fonksiyon/tip), karmaşıklık içeride kalır. Değişen dış bağımlılıklar (Drive API, dosya sistemi, saat) bir trait seam'inin arkasına alınır ve modüle **dışarıdan verilir**; testler bu seam'de in-memory adapter kullanır. Tek adapter'ı olan seam hipotetiktir — gerçek bir ikinci adapter (ör. test fake'i) yoksa seam açılmaz.
- **Uzun işler** (`tokio`) Tauri'nin async runtime'ında (`tauri::async_runtime`) koşar; UI thread'i ve komut handler'ları bloklanmaz. İlerleme, frontend'e Tauri event'leriyle akıtılır.
- **Pencereler ve yaşam döngüsü:** iki pencere vardır: `main` ve `tray-widget` (360×440, başlangıçta gizli, görev çubuğunda yok, her zaman üstte). `main` kapatılınca gizlenir, uygulama tepside yaşar; gerçek çıkış yalnızca `shell::quit` (tepsi menüsü, palet, widget). Widget odak kaybında gizlenir; tepsi tıklamasının yarattığı blur'dan sonraki 200 ms içindeki toggle yutulur (kapat-aç titremesi yok). Her `core` dosyası pencere olaylarından yalnızca kendi etiketini işler; `lib.rs` tümünü sırayla yönlendirir.
- **Global kısayollar Rust'ta kaydedilir** (`tauri-plugin-global-shortcut`, `on_shortcut`). Kayıt başarısızsa (başka program tutuyorsa) uygulama `warn` loglar ve devam eder; durum `core_status` ile UI'a raporlanır. Frontend'e yalnızca sonuç event'i gider (`vanta://open-command-palette`), bu yüzden JS tarafına global-shortcut izni verilmez.

### 3.3 IPC Sözleşmesi
- Her `#[tauri::command]` `AppResult<T>` döner; hata frontend'e `{ kind, message }` olarak serileşir.
- Rust tipleri `serde(rename_all = "camelCase")` ile serileşir ve `src/lib/tauri.ts` içinde **birebir** aynalanır.
- `src/lib/tauri.ts` `@tauri-apps/api`'yi import eden **tek** dosyadır. Feature'lar `ipc.*` ve `appWindow.*` çağırır; string ile `invoke` yapılmaz.
- Komut eklemek = aynı değişiklikte: Rust komutu + `generate_handler!` kaydı + `Commands` tablosu girdisi + (gerekirse) capability izni.

### 3.4 Frontend Modülerliği
```
src/
├── main.tsx / App.tsx    # Kök; App pencere etiketine göre MainShell ya da TrayWidget'ı lazy yükler
├── index.css             # Tailwind v4 + Obsidian Bento tokenları (tek kaynak)
├── app/                  # Uygulama geneli durum ve metadata (feature'lardan bağımsız)
│   ├── navigation.ts     # PageId, nav grupları (Faz 1–3), planlı modül metinleri — saf veri
│   ├── ui-store.ts       # zustand: sayfa, sol menü, palet, kalıcı tercihler (localStorage, sürümlü)
│   └── core-status.ts    # app_info + core_status anlık görüntüsü, pencere başına bir kez yüklenir
├── lib/
│   ├── tauri.ts          # Tipli IPC seam'i (ipc, events, appWindow, currentWindowLabel)
│   ├── use-subscription.ts # Async Tauri aboneliği için güvenli hook
│   └── utils.ts          # cn() (clsx + tailwind-merge)
├── components/ui/        # shadcn/ui uyumlu, domain bilgisi olmayan primitive'ler (button, badge, panel…)
├── components/brand/     # LogoMark
└── features/             # Feature-based: her feature kendi bileşen/hook'u ile
    ├── shell/            # MainShell (sayfa kompozisyonu), TitleBar, Sidebar
    ├── command-palette/  # cmdk paleti + commandRegistry (modüllerin komut eklediği seam)
    ├── tray/             # TrayWidget (tray-widget penceresi)
    ├── overview/ library/ cloud-save/ settings/
    └── planned/          # Faz 2/3 modülleri için ortak önizleme sayfası
```
- Feature'lar `app/`, `lib/`, `components/` import eder; bir feature başka bir feature'ın iç dosyasını import etmez. İstisna: `shell/MainShell` sayfaları birleştiren kompozisyon köküdür ve her feature'ın sayfa bileşenini import eder.
- **Komut paleti seam'i:** bir modül palete `registerCommandProvider(id, () => commands)` ile komut ekler; palet UI'ına dokunmaz. Provider'lar her açılışta çağrılır, başlıklar canlı durumu yansıtabilir.
- Uygulama geneli state `src/app/` altındaki zustand store'larında; feature'a özgü state o feature'ın store'unda. Bileşenler selector ile yalnızca ihtiyaç duydukları dilimi okur.
- Her pencere yalnızca kendi UI chunk'ını yükler (`React.lazy`); palet ilk açılıştan önce boşta önceden yüklenir.
- `components/ui` primitive'leri shadcn/ui kalıbını izler (`cva` varyantları + `cn`), `components.json` ile CLI uyumludur.

## 4. Tasarım Sistemi — "Obsidian Bento"

Tokenların tek kaynağı `src/index.css`'tir; bileşenler ham hex değil semantik utility kullanır (`bg-surface`, `border-hairline`, `text-muted-foreground`…).

| Token | Değer | Kullanım |
|---|---|---|
| `canvas` | `#09090B` | Uygulama arka planı (pencere `backgroundColor` ile aynı → beyaz flaş yok) |
| `surface` | `#111114` | Bento kartları |
| `elevated` | `#18181B` | Hover, popover, palet |
| `elevated-hover` | `#1F1F23` | Elevated yüzeyin hover hali |
| `hairline` | `rgba(255,255,255,0.07)` | 1px kenarlıklar |
| `text-faint` | `#85858F` | Üçüncül metin; surface/elevated üzerinde ≥4.5:1 |
| `brand` | `#7C6CFF` | Electric Indigo — varsayılan vurgu (gösterge, odak halkası) |
| `brand-strong` | `#6656F5` | Dolu butonlar; beyaz metinle ≥4.5:1 |
| `brand-alt` | `#4FC3D9` | Slate Cyan — ikincil vurgu, durum |
| `ambient` | `rgb(124 108 255 / .14)` | Ambiyans parıltısı; oyun detayında kapaktan türetilen renkle runtime'da ezilir |

**Tipografi**
- UI metni: **Geist** (yedek: Inter, system-ui) — `font-sans`.
- **Tüm sayısal telemetri** (süre, boyut, sıcaklık, hız, sürüm): **JetBrains Mono** + `tabular-nums` — `numeric` utility'si.
- Fontlar `@fontsource-variable` ile pakete gömülüdür; çalışma zamanında ağ isteği yoktur.

**Hareket**
- `framer-motion`; süreler 150–500 ms, `ease-out` eğrileri. `MotionConfig reducedMotion="user"` köke bağlıdır — sistemde "animasyonları azalt" açıksa saygı gösterilir.

**Pencere**
- `decorations: false` + özel `TitleBar` (`data-tauri-drag-region`), 1280×800 başlangıç, 1024×680 minimum.
- Mica: Faz 1 shell işinde `window-vibrancy` ile eklenecek; `canvas` tokenı opak yedek olarak kalır.

## 5. Güvenlik & Gizli Bilgiler
- API anahtarı, OAuth client secret, refresh token **asla** kaynak koda, `tauri.conf.json`'a, `.env`'e commit edilmez veya `tauri-plugin-store` JSON'una düz metin yazılmaz.
- Kullanıcıya ait kimlik bilgileri **Windows Credential Manager** (DPAPI korumalı) içinde tutulur; yalnızca Rust tarafı okur, frontend'e token gönderilmez.
- Dış URL açma yalnızca `shell:allow-open` ile ve yalnızca `https://` için; kullanıcı girdisiyle süreç başlatılmaz.
- CSP `tauri.conf.json` içindedir; yeni bir dış kaynak (ör. görsel CDN) eklemek bilinçli bir CSP değişikliğidir. Uzak görseller tercihen Rust tarafında indirilip yerel önbellekten (`asset:`) sunulur.

## 6. Karar Kaydı
| Tarih | Karar | Gerekçe |
|---|---|---|
| 2026-12-12 | Tauri **v2** (stable) — v3 alpha değil | Faz 1 için kararlı plugin ekosistemi |
| 2026-12-12 | `src-tauri` lib'i yalnızca `rlib` | Sadece Windows masaüstü; mobil `staticlib/cdylib` gereksiz derleme süresi |
| 2026-12-12 | `clippy::unwrap_used/expect_used/panic = deny` | Panik yerine `AppError` ile hata yayılımı zorunlu |
| 2026-12-12 | Modüller arası iletişim yalnızca `EventBus` | Modüller bağımsız test edilir, eklenip çıkarılabilir |
| 2026-12-12 | `rust-version` = kurulu stable (1.95) | Düşük MSRV, Cargo'nun MSRV-aware resolver'ı ile eski Tauri crate'lerini seçtiriyor ve npm paketleriyle major/minor uyuşmazlığı (Tauri CLI hatası) doğuruyor. Rust crate ↔ `@tauri-apps/*` sürümleri aynı minor'da tutulur |
| 2026-12-12 | `pnpm tauri` → `scripts/tauri.mjs` sarmalayıcısı | Bu makinede VS Community 2026 C++ araç seti eksik; sarmalayıcı x64 araç seti tam olan kurulumun `vcvars64.bat` ortamını yükler |
| 2026-12-13 | Capability'ler pencere başına ayrı dosya; JS global-shortcut izinleri kaldırıldı | En az yetki: widget yalnızca `core:default`; kısayollar Rust'ta kaydedildiği için webview'ın kısayol kaydetmesine gerek yok |
| 2026-12-13 | `main` kapatılınca tepsiye gizlenir | Komut merkezi arka planda yaşar; global kısayol ve tepsi her zaman çalışır. Çıkış açık bir eylemdir |
| 2026-12-13 | Router kütüphanesi yok; sayfa `ui-store.page` | Tek pencereli masaüstü kabuğu, derin link/geri tuşu ihtiyacı yok. İhtiyaç doğarsa yeniden değerlendirilir |
