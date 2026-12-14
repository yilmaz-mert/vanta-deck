/**
 * Pure rules of the maintenance center: which caches are shader caches,
 * what counts as cleanable, how ready the runtimes are. Type-only imports:
 * also run by Node's test runner (`pnpm test`).
 */
import type { CacheId, CacheTarget, RuntimeStatus } from "@/lib/tauri";

/** GPU/driver shader caches: harmless to delete, but games rebuild them on the next launch. */
export const SHADER_CACHES: ReadonlySet<CacheId> = new Set<CacheId>(["directXShader", "nvidiaDx", "nvidiaGl", "amdDx"]);

export type CacheCategory = "shader" | "temp" | "backups";

export const CATEGORY_LABELS: Record<CacheCategory, string> = {
  shader: "Gölgelendirici önbellekleri",
  temp: "Geçici dosyalar",
  backups: "Eski yedekler",
};

export function categoryOf(id: CacheId): CacheCategory {
  if (SHADER_CACHES.has(id)) return "shader";
  return id === "userTemp" ? "temp" : "backups";
}

/** A target that exists on this PC and has something to remove. */
export function isCleanable(target: CacheTarget): boolean {
  return target.path !== null && target.bytes > 0;
}

/** What a clean of everything would free. */
export function cleanableBytes(caches: readonly CacheTarget[]): number {
  return caches.filter(isCleanable).reduce((sum, c) => sum + c.bytes, 0);
}

/** Cleanable bytes per category, biggest first; empty categories are left out. */
export function cleanableByCategory(caches: readonly CacheTarget[]): Array<{ category: CacheCategory; bytes: number }> {
  const totals = new Map<CacheCategory, number>();
  for (const c of caches.filter(isCleanable)) {
    const category = categoryOf(c.id);
    totals.set(category, (totals.get(category) ?? 0) + c.bytes);
  }
  return [...totals].map(([category, bytes]) => ({ category, bytes })).sort((a, b) => b.bytes - a.bytes);
}

/** Targets pre-ticked when the list opens: never a shader cache (it costs a rebuild), and never the PC-wide `%TEMP%`. */
export function defaultSelection(caches: readonly CacheTarget[]): Set<CacheId> {
  return new Set(caches.filter((c) => isCleanable(c) && !SHADER_CACHES.has(c.id) && c.id !== "userTemp").map((c) => c.id));
}

/** `installed` of `total` runtimes. */
export function runtimeReadiness(runtimes: readonly RuntimeStatus[]): { ready: number; total: number; missing: number } {
  const ready = runtimes.filter((r) => r.state === "installed").length;
  return { ready, total: runtimes.length, missing: runtimes.length - ready };
}
