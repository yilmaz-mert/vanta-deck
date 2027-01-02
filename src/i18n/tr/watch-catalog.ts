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
  sorts: { added: "Son eklenen", name: "Ada göre", episodes: "En çok bölümü olan", year: "Yıla göre" },
  /** The one kind there is, in place of the tabs: `Anime · 1.257`. */
  only: (kind: string, count: string) => `${kind} · ${count}`,
  views: { label: "Görünüm", list: "Liste", grid: "Izgara" },
  /** The button of the filters, and how many are on. */
  filter: "Süz",
  filterOn: (n: number) => `Süz (${n})`,
  filters: { title: "Süz", fresh: "Yalnızca yeniler", freshHint: "Son bakışından sonra gelenler", batch: "Toplu paketi olanlar", batchHint: "Bir sezonun tamamı tek indirmede", clear: "Temizle" },
  /** Since the page was last opened. */
  fresh: "Yeni",
  /** A whole season comes in one download. */
  batch: "Toplu paket",
  batchSpan: (first: number, last: number) => (first === last ? `Toplu paket · ${first}. bölüm` : `Toplu paket · ${first}–${last}. bölümler`),
  days: { today: "Bugün", yesterday: "Dün" },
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
    /** `540 / 1.257 dizi okundu · 12.400 kayıt`. */
    countedOf: "{read} / {all} yapım okundu",
    counted: "{read} yapım okundu",
    records: " · {records} kayıt",
    /** Fewer were read than a moment ago: the program began again. */
    restarted: "Baştan okunuyor",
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
    both: (query: string) => `Süzgeçlere uyanlar arasında «${query}» ile eşleşen bir yapım yok.`,
    filters: "Seçtiğin süzgeçlere uyan bir yapım yok.",
  },
  notFound: "Bu yapım artık katalogda değil",
  notFoundBody: "Katalog yenilenirken kaldırılmış olabilir.",
};
