# İzleme Kataloğu'na kendi programını bağlamak

İzleme Kataloğu'nu tek bir program doldurur: senin yazdığın, ayrı depoda duran, yayınını senin imzaladığın program. Vanta Deck onu indirir, denetler, çalıştırır ve yanıtını sayfaya yazar. Oyun Kataloğu ile `fitgirl-sync` arasındaki yöntemin aynısıdır. Başka kaynak eklenemez.

Katalog, dağıtma hakkın olan içerik içindir: kendi yapımların ya da lisansı buna izin verenler.

Kod: `core/source_tool` (ne zaman çalışır, süreç), `core/released_program.rs` (yayın, imza, sürüm klasörü), `modules/watch_catalog` (bağlantı ve yanıtın okunması).

## Nasıl işler

1. Sayfa ilk açıldığında Vanta, deponun en yeni yayınından `watch-source.json` ile imzasını indirir.
2. İmzayı, içine gömülü açık anahtarla denetler. Tutmazsa hiçbir şey inmez.
3. Programı indirir; boyutu ve SHA-256'yı bu dosyayla karşılaştırır. İkisi de her çalıştırmada yeniden denetlenir.
4. `status` ile programın çalıştığını görür, sonra `sync` ve `catalog` komutlarını verir.
5. `catalog` yanıtını kendi veritabanına yazar. Afişleri yalnızca ekrana gelince indirir.
6. Sonra günde bir kez ve Yenile'ye basılınca çalışır. Arada açık kalan bir süreç yoktur.

Bir şey ters giderse sayfadaki liste olduğu gibi kalır.

## Programın yapacakları

Windows için tek bir `.exe`, en çok 32 MB. Dili sana kalmış. Her komut şöyle çağrılır:

```text
watch-source.exe <komut> --db <dosya>
```

`<dosya>` programın kendi veritabanıdır. Yeri Vanta'dan gelir, içi programa aittir.

| Komut | İşi | stdout |
|---|---|---|
| `status` | Çalıştığını gösterir. Veritabanı henüz yokken de çağrılır | Yanıtın başı (aşağıda) ya da bir hata |
| `sync` | Kaynağını okur, veritabanına yazar | Boş olmayan herhangi bir metin |
| `catalog` | Bildiği her şeyi verir, ağa çıkmaz | Yanıtın tamamı |

- Başarıda çıkış kodu `0`, hatada başka bir sayıdır.
- Her an kapatılabilir. Yarım kalan `sync` bir sonrakinde kaldığı yerden sürmelidir.
- 120 saniye hiçbir şey yazmazsa kapatılır.
- Bir yanıt en çok 64 MB olabilir.

### İlerleme

`sync` sürerken stderr'e, satır başına bir JSON:

```json
{"progress":{"read":100,"total":400,"found":90,"records":1200}}
```

`read` okunan, `total` toplam (bilinmiyorsa yazma), `found` bulunan yapım, `records` kaydedilen kayıt sayısıdır (son ikisi isteğe bağlı). İlk okumada sayfa, yüzdenin altında `read`, `total` ve `records`'u yazar. Başka satırlar da yazabilirsin, Vanta onları geçer.

### Hata

stderr'in **son** satırı:

```json
{"error":{"code":"unreachable"}}
```

| `code` | Anlamı | Vanta ne yapar |
|---|---|---|
| `unreachable` | Kaynağa ulaşılamadı | Söyler, 6 saat sonra yeniden dener |
| `blocked`, `unexpected_answer` | Kaynak reddetti ya da anlamsız yanıt verdi | Aynısı |
| `format_changed` | Kaynak değişti, programın yenilenmesi gerekiyor | Aynısı; yeni sürüm varsa Yenile onu alır |
| `busy` | Başka bir `sync` sürüyor | En çok 4 dakika bekler |
| `newer_database`, `database` | Veritabanı okunamıyor | Dosyayı siler, bir kez baştan okutur |

Başka bir kod "program çalışmadı" sayılır.

## `catalog` yanıtı

UTF-8 JSON:

```json
{
  "schema_version": 1,
  "cursor": "42",
  "complete": true,
  "items": [
    {
      "id": "film-1",
      "kind": "film",
      "anime": false,
      "name": "<ad>",
      "original_name": "<özgün ad>",
      "year": 2026,
      "genres": ["<tür>"],
      "runtime_minutes": 95,
      "summary": "<özet>",
      "cover_url": "https://<adres>/afis.jpg",
      "added_at": "2026-12-30T18:00:00Z",
      "magnet": "magnet:?xt=urn:btih:<özet>"
    },
    {
      "id": "dizi-1",
      "kind": "series",
      "name": "<ad>",
      "seasons": [
        {
          "number": 1,
          "magnet": "magnet:?xt=urn:btih:<sezonun tamamı>",
          "magnet_span": { "first": 1, "last": 12 },
          "episodes": [
            { "number": 1, "name": "<bölüm adı>", "runtime_minutes": 42, "magnet": "magnet:?xt=urn:btih:<özet>",
              "released_at": "2026-12-29T06:40:23Z", "quality": "1080p", "size": 1460000000 }
          ]
        }
      ]
    }
  ]
}
```

- `cursor`: bildiklerin değişince değişen herhangi bir metin.
- `complete`: kaynak en az bir kez sonuna dek okunduysa `true`. `false` iken Vanta hiçbir şey yazmaz.
- Listede olmayan yapım katalogdan çıkar: her seferinde hepsini ver. Boş liste hata sayılır, kataloğu silmez.
- Sayı olmayan ya da ondalıklı bölümler (`12.5`, `OVA`) `0`. sezona (özel bölümler) 1, 2, 3… diye yazılır; `name` bölümün kendi metnidir. Bu numaralar liste değişince kayabilir, bir özel bölüm adından tanınır.
- `kind` yalnızca `film` ya da `series`'tir. Anime, `series` (ya da `film`) olarak verilir ve `anime: true` ile işaretlenir; `anime` diye bir `kind` yoktur.

| Alan | Kural |
|---|---|
| `id` | Zorunlu. Hiç değişmez, en çok 200 bayt, listede bir kez |
| `kind` | Zorunlu: `film` ya da `series` |
| `name` | Zorunlu, en çok 300 karakter |
| `anime` | `true` ise yalnızca Anime sekmesinde durur, film de olsa |
| `genres` | En çok 12; sayfada yazdığın gibi görünür |
| `cover_url` | `https`, herkese açık bir adres, en çok 4 MB. Yoksa sade bir plaka görünür |
| `added_at` | "Son eklenen" sıralaması buna bakar. Yoksa ilk görüldüğü an |
| `magnet` | Film ya da dizinin tamamı, bir sezon ya da bir bölüm için. Olmayan yerde indirme düğmesi çıkmaz |
| `magnet_span` | Sezonun `magnet`'inin hangi bölümleri tuttuğu (`first` ≤ `last`). Yalnızca `magnet` varken sayılır. Tek sezonu olan ve paketi bütün bölümleri tutan yapımda sayfanın asıl düğmesi "Sezonu indir…" olur |
| `released_at` | Bölümün indirmesinin çıktığı an (RFC 3339). Gelecekteki bir an şimdiye indirilir |
| `quality` | `1080p` gibi, en çok 16 karakter |
| `size` | Bayt; `0` ya da bilinmiyorsa yazma |

Zorunlu üç alan dışındaki her şey isteğe bağlıdır. Kurala uymayan yapım atlanır, ötekiler kalır. Magnet adresleri sayfaya gönderilmez; İndir yalnızca indirme penceresini açar.

## Yayından önce denemek

Anahtar ve yayın gerekmez. PowerShell'de, kurulu Vanta Deck kapalıyken:

```powershell
$env:VANTA_WATCH_SOURCE = "D:\yol\watch-source.exe"
pnpm tauri dev
```

İzleme Kataloğu açılınca program çalışır. Atlanan yapımların nedeni konsolda yazar (`does not fit`). Bu yol yalnızca geliştirme derlemesinde vardır.

Geliştirme derlemesi, kurulu uygulamanın veritabanını kullanır: denediğin liste orada kalır, sonraki `catalog` onun yerine geçer.

## Bağlamak

**Bir kez, programın deposunda**

1. Anahtar çifti üret: `pnpm tauri signer generate -w <güvenli klasör>\watch-source.key`. Gizli anahtar ve parolası hiçbir depoya girmez; yalnızca programın deposunda, GitHub'ın gizli değerlerinde durur.
2. Yayın akışını kur. `fitgirl-sync`'in `.github/workflows/release.yml` ve `scripts/release-manifest.mjs` dosyaları örnek alınabilir; adları değiştirmek yeter.

**Her yayında** (`v<sürüm>` etiketi, sürüm `x.y.z` ve en az `0.1.0`) şu dosyalar bulunur:

- program
- `THIRD-PARTY-LICENSES.txt` ve `RUST-STANDARD-LIBRARY-LICENSES.html`
- `watch-source.json` ve imzası `watch-source.json.sig` (`pnpm tauri signer sign watch-source.json`)

```json
{
  "contract": 1,
  "version": "0.1.0",
  "program": {
    "name": "watch-source.exe",
    "url": "https://github.com/<hesap>/<depo>/releases/download/v0.1.0/<dosya>.exe",
    "sha256": "<64 küçük harfli onaltılık hane>",
    "size": 1234567
  },
  "licences": [
    { "name": "THIRD-PARTY-LICENSES.txt", "url": "…", "sha256": "…", "size": 1 },
    { "name": "RUST-STANDARD-LIBRARY-LICENSES.html", "url": "…", "sha256": "…", "size": 1 }
  ]
}
```

Adlar ve sıra buradaki gibi olmalıdır. Programı Rust ile yazmazsan ikinci lisans dosyası gereksizdir: onu aşağıdaki `source.rs`'te `licences` listesinden de çıkar.

**Vanta Deck'te üç dosya**

| Dosya | Ne yazılır |
|---|---|
| `src-tauri/src/modules/watch_catalog/source.rs` | `repo!` içine `<hesap>/<depo>` |
| `src-tauri/sidecars/watch-source.pub` | Açık anahtar (`watch-source.key.pub` dosyasının içi) |
| `src-tauri/sidecars/watch-source.LICENSE.txt` | Programın lisans metni |

Depo herkese açık olmalıdır: Vanta yayını giriş yapmadan indirir.

Sonra `cargo test -p vanta-deck watch_catalog`. Lisans yazılmadan anahtar konursa test bunu söyler. Bağlantı, bu üç değişikliği taşıyan Vanta Deck sürümüyle kullanıcılara ulaşır. Ondan sonra programın yeni sürümleri için Vanta'yı yenilemek gerekmez.
