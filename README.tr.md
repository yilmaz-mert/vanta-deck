[English](README.md) · **Türkçe**

# Vanta Deck

Windows için oyun ve bilgisayar yönetim merkezi. Oyun kütüphanen, kayıt yedeklerin, indirmelerin, sistem bakımı, ağ araçları ve fan kontrolü tek bir hızlı uygulamada. Çoğu işi klavyeden de yapabilirsin.

**[Son sürümü indir](https://github.com/yilmaz-mert/vanta-deck/releases/latest)**

![Oyun kütüphanesi](docs/screenshots/library-paper.webp)

## Kurulum

- **Gereksinimler:** 64 bit Windows 10 ya da 11 ve WebView2 (Windows 11'de hazır gelir). Şifreli DNS için Windows 11 gerekir.
- Son sürümün sayfasından `Vanta-Deck_<sürüm>_x64-setup.exe` dosyasını indirip çalıştır.
- Kurucunun henüz kod imzası yok, bu yüzden Windows SmartScreen uyarı gösterebilir. **Ek bilgi → Yine de çalıştır** seçeneğiyle devam et.
- **Güncellemeler** uygulamanın içinden gelir. Her güncelleme kurulmadan önce Vanta Deck'in imzasıyla doğrulanır.

## Özellikler

**Oyunlar**
- **Kütüphane:** oyun klasörlerini tarar; Steam, Epic, GOG ve Xbox oyunlarını bulur. Kapaklar Steam'den ve Xbox mağazasından gelir; kendi ücretsiz anahtarını girersen SteamGridDB'den de alınır. Oynama süreni tutar. Oyunlarını Oynuyorum, Bitirdim ya da Bıraktım diye işaretleyebilirsin.
- **Oyun sayfası:** yama notları, PCGamingWiki bilgileri, ekran görüntüleri ve oyunun kendi görselinden alınan bir renk tonu.
- **Cloud Save:** oyun kapanınca kayıtlarını sıkıştırıp **kendi Google Drive'ına** yedekler ve eski sürümleri saklar. İstediğin sürümü geri yükleyebilirsin. Kayıt yerleri Ludusavi listesinden gelir, kendin de ekleyebilirsin.
- **Katalog ve indirmeler:** FitGirl Repacks listesini küçük, ayrı bir araç ([fitgirl-sync](https://github.com/yilmaz-mert/fitgirl-sync)) günde bir kez senin bilgisayarında okur; istersen Hydra biçimindeki kendi kataloglarını da eklersin. İndirmeleri uygulamanın içindeki BitTorrent istemcisi yapar; hiçbir indirme sen onaylamadan başlamaz. Vanta Deck içerik barındırmaz, ne indirdiğin senin sorumluluğundadır.
- **Bitince kur:** indirme, kurulum, doğrulama, kütüphaneye ekleme ve temizlik arka arkaya kendiliğinden yapılır.

**Sistem**
- **Depolama:** disk doluluğu, klasör analizi ve uzun süredir oynamadığın büyük oyunlar için öneriler.
- **Bakım:** oyunların ihtiyaç duyduğu Visual C++, .NET ve DirectX bileşenlerini denetler. Yalnızca senin seçtiklerini silen güvenli bir önbellek temizleyicisi de var.
- **Otomasyon:** "oyun başlayınca indirmeleri duraklat ve güç planını değiştir" gibi kurallar kurarsın, oyun kapanınca geri alınırlar. Oyun modu hepsini tepsiden tek tıkla yapar.
- **Ağ:** Windows'un kendi istemcisiyle şifreli DNS (DNS over HTTPS) ve isteğe bağlı bir DPI aşma motoru.
- **Donanım:** canlı sıcaklık, hız ve yük değerleri, desteklenen anakartlarda fan eğrileri.
- **ClawdStage (isteğe bağlı):** [Claude Code](https://claude.com/claude-code)'un ne yaptığını Discord profilinde gösterir. **Ayarlar → Dev Mode** bölümünden kurulur.

**Her yerde**
- Komut paleti (`Ctrl+K`), tepsi paneli, vurgu rengi seçilebilen koyu ve açık temalar, Türkçe ve İngilizce.

## Ekran görüntüleri

| | |
|---|---|
| ![Bir oyunun sayfası: görseli, oynama süresi, teknik bilgileri ve Cloud Save yedekleri](docs/screenshots/game-paper.webp) | ![Cloud Save: her oyunun kendi Google Drive'ındaki yedekleri](docs/screenshots/cloud-save-paper.webp) |
| Oyun sayfası | Cloud Save |
| ![Donanım ve Fanlar: canlı sıcaklıklar ve fan eğrileri](docs/screenshots/hardware-paper.webp) | ![Ağ: şifreli DNS sağlayıcıları](docs/screenshots/network-paper.webp) |
| Donanım ve fanlar | Şifreli DNS |

## Gizlilik ve güvenlik

- Hesap açman gerekmez, kullanım verisi toplanmaz. Uygulama yalnızca bir özelliğin ihtiyacı olduğunda internete çıkar: Google Drive, SteamGridDB, Steam, Xbox mağazası, PCGamingWiki, FitGirl sitesi ve görsel sunucuları, senin katalogların ve GitHub (güncellemeler).
- Cloud Save, Google'ın `drive.file` iznini kullanır: Vanta Deck yalnızca kendi oluşturduğu dosyaları görür, Drive'ının geri kalanını göremez.
- Anahtarlar ve oturum bilgileri Windows Kimlik Bilgisi Yöneticisi'nde saklanır, düz dosyaya hiç yazılmaz.
- Uygulamanın kendisi hiçbir zaman yönetici olarak çalışmaz. Yönetici izni gereken değişikliklerde (DNS ayarları, isteğe bağlı servisler) Windows'un onay penceresi bir kez çıkar.
- **İsteğe bağlı servisler:** DPI motoru ve fan kontrolü Windows servisi olarak çalışır. **Ayarlar → Sistem servisleri** bölümünden sen kurmadıkça kapalıdır, aynı yerden kaldırabilirsin.
- **ClawdStage** ayrıca indirilir; sen kurup açmadan ve onay vermeden çalışmaz. Çalışırken proje klasörünün adı ve Claude Code'un ne yaptığı Discord profilinde görünür. Kartta neyin görüneceğini sen seçersin; istemlerin, komutların ve dosya içeriklerin hiç görünmez. Kartın resimleri jsDelivr'den gelir. Proje düğmesini açarsan ClawdStage, projenin herkese açık olup olmadığını GitHub'a hesap kullanmadan sorar; gizlediğin projeleri hiç sormaz. ClawdStage açıkken Vanta Deck, GitHub'da daha yeni bir ClawdStage olup olmadığına bakar ve onu yalnızca sen güncelleme düğmesine basınca kurar.

## Kaynak koddan derleme

Gerekenler:
- Node.js 24 ve pnpm 12.29;
- Rust 1.95 ya da daha yenisi (MSVC);
- x64 C++ araç setiyle birlikte Visual Studio Build Tools.

```sh
pnpm install
pnpm sidecar:fetch   # sürümü sabitlenmiş kurulum motorunu indirir, SHA-256'sını doğrular
pnpm tauri dev       # geliştirme modunda çalıştırır
pnpm tauri build     # kurucuyu derler
```

`pnpm tauri` MSVC ortamını kendisi yükler. Kendi derlemende hazır Google istemcisi bulunmaz; Cloud Save'i kullanmak için **Gelişmiş** bölümünden kendi istemcinle bağlan.

Denetimler: `pnpm build`, `pnpm test` ve `src-tauri` içinde `cargo test --workspace` / `cargo clippy --workspace --all-targets`.

## Üçüncü taraf bileşenler

- [librqbit](https://github.com/ikatson/rqbit): BitTorrent motoru.
- [arc-unpacker](https://github.com/JoeyKhd/arc-unpacker) (MIT / Apache-2.0): sessiz kurulum motoru [bunun bir fork'udur](https://github.com/yilmaz-mert/arc-unpacker).
- [WinDivert](https://reqrypt.org/windivert.html) (LGPL-3.0): yalnızca isteğe bağlı DPI servisinin kullandığı paket sürücüsü.
- [PawnIO](https://pawnio.eu/): yalnızca isteğe bağlı fan servisinin kullandığı donanım erişim sürücüsü.
- [ClawdStage](https://github.com/yilmaz-mert/clawdstage) (MIT): kurucunun içinde yoktur, yalnızca sen kurarsan indirilir.
- [Ludusavi listesi](https://github.com/mtkennerly/ludusavi-manifest): oyunların kayıt yerleri.
- [SteamGridDB](https://www.steamgriddb.com/) ve [PCGamingWiki](https://www.pcgamingwiki.com/): görseller ve oyun bilgileri.

## Lisans

Vanta Deck [MIT Lisansı](LICENSE) ile yayımlanır. Yukarıdaki üçüncü taraf bileşenler kendi lisanslarını korur.
