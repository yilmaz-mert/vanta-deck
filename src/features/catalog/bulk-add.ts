/**
 * Adding several catalog addresses in one go (pure; run by `pnpm test`). Each
 * address takes the same way as a single one (`catalog_add_source`: Rust
 * checks, downloads and stores it); this only splits the text and keeps order.
 */
export interface BulkResult {
  added: number;
  /** In the order they were pasted, each with its own reason. */
  failed: { url: string; message: string }[];
}

/** The suggested catalogs not added yet, in the list's order (both sides carry the address as Rust stores it). */
export function notAdded<T extends { url: string }>(list: readonly T[], sources: readonly { url: string }[]): T[] {
  const have = new Set(sources.map((s) => s.url));
  return list.filter((c) => !have.has(c.url));
}

/** The pasted addresses, one per line (an address has no spaces, so any gap splits), each once. */
export function parseAddresses(text: string): string[] {
  return [...new Set(text.split(/\s+/).filter((part) => part !== ""))];
}

/**
 * One after the other; an address that fails does not stop the rest. `first` is true until one has
 * been added: with "only the first stays on", that one stays on and the ones after it are turned off.
 */
export async function addAll(
  urls: readonly string[],
  add: (url: string, first: boolean) => Promise<unknown>,
  describe: (error: unknown) => string,
  onStart: (index: number) => void = () => {},
): Promise<BulkResult> {
  const result: BulkResult = { added: 0, failed: [] };
  for (const [index, url] of urls.entries()) {
    onStart(index);
    try {
      await add(url, result.added === 0);
      result.added += 1;
    } catch (error) {
      result.failed.push({ url, message: describe(error) });
    }
  }
  return result;
}
