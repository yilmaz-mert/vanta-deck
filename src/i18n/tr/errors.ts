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
};
