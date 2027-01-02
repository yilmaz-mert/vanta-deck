/** İzleme Kataloğu: films, series and anime to choose from. What it shares with the library is in `media`. */

/** `2020'ler`, `2010'lar`: as the tens (or the hundred) are spoken. */
const decade = (year: number): string => `${year}'${[1, 3, 4, 6, 9].includes(Math.floor(year / 10) % 10) ? "lar" : "ler"}`;

export const watchCatalog = {
  list: "Katalogdaki yapımlar",
  searchIn: "Katalogda ara",
  genre: "Tür",
  anyGenre: "Her tür",
  year: "Yıl",
  anyYear: "Her yıl",
  decade,
  sorts: { added: "Son eklenen", year: "Yeniden eskiye", name: "Ada göre" },
  /** The way from a row to its tab; the long one is read aloud. */
  all: "Tümü",
  allOf: (tab: string) => `${tab}: tümünü göster`,
  empty: { title: "Katalog henüz boş", body: "Filmler, diziler ve animeler burada listelenecek. Katalog henüz bir kaynağa bağlı değil." },
  refresh: "Yenile",
  /** Opens the download window; nothing downloads before it is confirmed there. */
  download: "İndir…",
  downloadOf: (name: string) => `${name}: indir`,
  /** Several parts and no whole: its page lists them. */
  choose: "Bölüm seç",
  chooseOf: (name: string) => `${name}: indirilecek bölümü seç`,
  seasonDownload: "Sezonu indir…",
  noLink: "Bağlantı yok",
  /** In place of the list until the source was read once. */
  first: {
    title: "Katalog hazırlanıyor",
    body: "Liste ilk kez okunuyor. Beklemen gerekmez, sen gezinirken de devam eder.",
    steps: { downloading: "Katalog programı indiriliyor", reading: "Kaynak okunuyor", storing: "Liste kaydediliyor" },
    failed: "Katalog hazırlanamadı",
  },
  /** Over the list, before the reason; what was read before stays listed. */
  refreshFailedHere: "Katalog yenilenemedi.",
  notices: {
    readFailed: "Katalog okunamadı",
    refreshed: "Katalog yenilendi",
    added: (n: number) => `${n} yeni yapım eklendi.`,
    nothingNew: "Yeni yapım yok.",
    refreshFailed: "Katalog yenilenemedi",
    sendFailed: "İndirme açılamadı",
  },
  /** A tab that holds nothing, while others do. */
  noneOf: "Bu sekme henüz boş",
  noneOfBody: "Katalogda bu türden bir yapım yok. Ötekiler Hepsi sekmesinde.",
  noMatch: {
    title: "Eşleşen yapım yok",
    both: (query: string) => `Seçtiğin tür ve yılda «${query}» ile eşleşen bir yapım yok.`,
    filters: "Seçtiğin tür ve yıla uyan bir yapım yok.",
  },
  notFound: "Bu yapım artık katalogda değil",
  notFoundBody: "Katalog yenilenirken kaldırılmış olabilir.",
};
