/** `2 sürüyor, 1 duraklatıldı`: each count with its word, and only what there is. */
export const counted = (...parts: [number, string][]): string =>
  parts
    .filter(([n]) => n > 0)
    .map(([n, word]) => `${n} ${word}`)
    .join(", ");
