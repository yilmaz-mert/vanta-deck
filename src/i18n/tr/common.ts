/** Shared words: buttons, states, units. */
export const common = {
  close: "Kapat",
  dismissNotice: "Bildirimi kapat",
  cancel: "Vazgeç",
  save: "Kaydet",
  back: "Geri",
  change: "Değiştir",
  apply: "Uygula",
  retry: "Yeniden dene",
  clearSearch: "Aramayı temizle",
  copied: "Kopyalandı",
  copyPath: "Yolu kopyala",
  openInExplorer: "Gezgin'de aç",
  image: "Görsel",
  perSecond: "sn",
  now: "şimdi",
  seconds: (n: number) => `${n} sn`,
  minutes: (n: number) => `${n} dk`,
  /** `%42` in Turkish, `42%` in English. */
  percent: (value: number | string) => `%${value}`,
};
