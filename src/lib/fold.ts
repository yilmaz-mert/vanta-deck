/** Lower case without accents, for every search: "gorunum" and "GÖRÜNÜM" find "Görünüm", "iron" finds "Iron" also in Turkish. Pure. */
export const fold = (text: string): string => text.toLowerCase().normalize("NFD").replace(/\p{M}/gu, "").replaceAll("ı", "i");
