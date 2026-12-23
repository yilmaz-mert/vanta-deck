/** Overview: the last played game on a stage, a quiet row, the next covers and the catalog. */
export const overview = {
  cloud: {
    disconnected: "Google Drive bağlı değil",
    reading: "Okunuyor…",
    noLocation: "Kayıt konumu yok",
    pending: "Yeni kayıt, yedek bekliyor",
    never: "Henüz yedeklenmedi",
    backedUp: (ago: string) => `Yedekli, ${ago}`,
  },
  hero: {
    emptyTitle: "Kütüphanen henüz boş",
    emptyBody:
      "Bir oyun klasörü eklediğinde son oynadığın oyun burada, oynama süresi ve yedek durumuyla birlikte tek tıkla başlatılabilir halde görünür.",
    openLibrary: "Kütüphaneyi aç",
    lastPlayed: "Son oynanan",
    featured: "Öne çıkan",
    runningNow: "Şu an çalışıyor",
    totalTime: "Toplam süre",
    notPlayed: "Henüz oynanmadı",
    details: "Ayrıntılar",
  },
  activity: {
    /** Read aloud in the tray when it changes; the running numbers are not. */
    status: (downloads: number, installing: string | null) =>
      [downloads > 0 ? `${downloads} indirme sürüyor` : "", installing === null ? "" : `${installing} kuruluyor`].filter(Boolean).join(", "),
  },
  recent: {
    played: "Son oynananlar",
    added: "Son eklenenler",
    library: "Kütüphane",
    count: (games: string, size: string | null) => (size === null ? `${games} oyun` : `${games} oyun · ${size}`),
  },
  quiet: {
    drives: "Sürücüler",
    free: (bytes: string) => `${bytes} boş`,
    driveLine: (mount: string, percent: string, drives: number) => `${mount} · ${percent} dolu${drives > 1 ? ` · ${drives} sürücü` : ""}`,
    care: "Bakım",
    cleanable: "temizlenebilir",
    cloud: "Cloud Save",
    notConnected: "Bağlı değil",
    connect: "Google Drive'ı bağla",
    desktopOnly: "Masaüstünde çalışır",
    pending: (n: string) => `${n} bekliyor`,
    upToDate: "Güncel",
    connected: "Bağlı",
    noneTracked: "takip edilen oyun yok",
    cloudLine: (games: string, ago: string) => `${games} oyun · ${ago}`,
    downloads: "İndirmeler",
    idle: "Boşta",
    noDownloads: "indirme yok",
    downloading: (n: string) => `${n} indiriliyor`,
    installing: "Kuruluyor",
  },
  repacks: {
    title: "Katalogdan son düşenler",
    seeAll: "Tümünü gör",
    noSources: "Henüz katalog kaynağı yok. Bir JSON katalog adresi eklediğinde en yeni oyunlar burada görünür.",
    addSource: "Kaynak ekle",
    reading: "Okunuyor…",
    empty: "Kataloglarda gösterilecek oyun yok.",
    total: (count: string) => `Katalogda ${count} oyun`,
  },
};
