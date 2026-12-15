/**
 * Failures Rust reports with a stable code (`core::error::ErrorCode`);
 * `src/lib/error-text.ts` maps each code here. Rust's own Turkish text is
 * only the fallback for codes this dictionary does not know.
 */
export const errors = {
  status: (status: number) => `Sunucu ${status} yanıtı verdi`,
  timeout: "Sunucu zamanında yanıt vermedi",
  redirect: "Yönlendirme reddedildi (yalnızca https ve genel adresler)",
  connect: "Sunucuya bağlanılamadı",
  network: "Ağ hatası",
  tooLarge: (mb: number) => `Yanıt ${mb} MB sınırını aşıyor`,
  cloudflare: "Kaynak Cloudflare tarayıcı doğrulaması istiyor",
  verifyCancelled: "Kaynak doğrulaması iptal edildi: doğrulama penceresi kapatıldı",
  verifyTimeout: (secs: number) => `Kaynak doğrulaması ${secs} saniyede tamamlanmadı`,
  metadataTimeout: (secs: number) => `Meta veri ${secs} saniyede alınamadı; şu an paylaşan kimse olmayabilir`,
  launchArgsControl: "Başlatma argümanları satır sonu ya da denetim karakteri içeremez",
  launchArgsQuote: "Başlatma argümanlarında kapanmamış tırnak var",
  launchArgsTooLong: (max: number) => `Başlatma argümanları en fazla ${max} karakter olabilir`,
  notesTooLong: (max: number) => `Not en fazla ${max} karakter olabilir`,
  /** Moving a game to another folder (`library::mover::MoveError`). */
  move: {
    running: "Oyun çalışırken taşınamaz; önce oyunu kapat.",
    busy: "Başka bir oyun taşınıyor; bitmesini bekle.",
    inProgress: "Oyun taşınıyor; taşıma bitince yeniden dene.",
    steam: "Steam oyunlarını Steam → Ayarlar → Depolama üzerinden taşıyın.",
    sourceMissing: "Oyun klasörü bulunamadı.",
    sourceLink: "Oyun klasörü bir bağlantı (symlink/junction); taşınamaz.",
    sourceShared: "Oyun klasörü ortak bir klasör ya da sürücünün kendisi; taşınsaydı içindeki başka dosyalar da giderdi.",
    sharedWithGame: "Bu klasörde kütüphanedeki başka bir oyun da var; taşınamaz.",
    targetInvalid: "Hedef, var olan bir klasör olmalı.",
    targetSystem: "Sistem klasörlerine (Windows, Program Files, sistem sürücüsünün kökü) taşınamaz; başka bir klasör seç.",
    sameFolder: "Oyun zaten bu klasörde.",
    overlap: "Oyun kendi klasörünün içine ya da onu kapsayan klasörün üzerine taşınamaz.",
    targetExists: "Hedefte aynı adda dolu bir klasör var; üzerine yazılmadı.",
    noSpace: (needed: string, free: string) => `Hedef sürücüde yeterli yer yok: ${needed} gerekiyor, ${free} boş.`,
    spaceUnknown: "Hedef sürücünün boş alanı okunamadı; başka bir klasör seç.",
    cancelled: "Taşıma iptal edildi. Oyun eski yerinde, yarım kopya silindi.",
    verifyFailed: "Kopya kaynakla eşleşmedi ve silindi. Oyun eski yerinde.",
    recordChanged: "Oyun kaydı taşıma sırasında değişti. Oyun eski yerinde.",
    io: (os: number) => `Dosyalar taşınamadı (Windows hata kodu ${os}). Oyun eski yerinde.`,
  },
};
