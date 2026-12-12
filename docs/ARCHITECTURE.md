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
- Tauri capability'leri (`src-tauri/capabilities/`) en az yetki ilkesiyle tutulur: bir izin, onu kullanan özellikle aynı değişiklikte eklenir.

### 3.2 Modüler Çekirdek & Event Bus (Rust)
```
src-tauri/src/
├── lib.rs                # Sadece kablolama: plugin'ler, state, generate_handler!
├── core/                 # Modüllerden bağımsız ortak yapı taşları
│   ├── error.rs          # AppError (thiserror) — IPC seam'inden geçen tek hata tipi
│   ├── event_bus.rs      # EventBus + DomainEvent (tokio broadcast)
│   └── app_info.rs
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

### 3.3 IPC Sözleşmesi
- Her `#[tauri::command]` `AppResult<T>` döner; hata frontend'e `{ kind, message }` olarak serileşir.
- Rust tipleri `serde(rename_all = "camelCase")` ile serileşir ve `src/lib/tauri.ts` içinde **birebir** aynalanır.
- `src/lib/tauri.ts` `@tauri-apps/api`'yi import eden **tek** dosyadır. Feature'lar `ipc.*` ve `appWindow.*` çağırır; string ile `invoke` yapılmaz.
- Komut eklemek = aynı değişiklikte: Rust komutu + `generate_handler!` kaydı + `Commands` tablosu girdisi + (gerekirse) capability izni.

### 3.4 Frontend Modülerliği
```
src/
├── main.tsx / App.tsx    # Kök: provider'lar + shell
├── index.css             # Tailwind v4 + Obsidian Bento tokenları (tek kaynak)
├── lib/
│   ├── tauri.ts          # Tipli IPC seam'i
│   └── utils.ts          # cn() (clsx + tailwind-merge)
├── components/ui/        # shadcn/ui uyumlu, domain bilgisi olmayan primitive'ler
└── features/             # Feature-based: her feature kendi bileşen/hook/store'u ile
    ├── shell/            # TitleBar, layout, ReadyScreen
    ├── library/          # (Faz 1)
    ├── cloud-save/       # (Faz 1)
    └── palette/          # (Faz 1)
```
- Bir feature başka bir feature'ın iç dosyasını import etmez; paylaşılacak şey `components/ui` veya `lib`'e taşınır.
- Global state `zustand` ile, **feature başına bir store**; bileşenler selector ile yalnızca ihtiyaç duydukları dilimi okur.
- `components/ui` primitive'leri shadcn/ui kalıbını izler (`cva` varyantları + `cn`), `components.json` ile CLI uyumludur.

## 4. Tasarım Sistemi — "Obsidian Bento"

Tokenların tek kaynağı `src/index.css`'tir; bileşenler ham hex değil semantik utility kullanır (`bg-surface`, `border-hairline`, `text-muted-foreground`…).

| Token | Değer | Kullanım |
|---|---|---|
| `canvas` | `#09090B` | Uygulama arka planı (pencere `backgroundColor` ile aynı → beyaz flaş yok) |
| `surface` | `#111114` | Bento kartları |
| `elevated` | `#18181B` | Hover, popover, palet |
| `hairline` | `rgba(255,255,255,0.07)` | 1px kenarlıklar |
| `brand` | `#7C6CFF` | Electric Indigo — varsayılan vurgu |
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
