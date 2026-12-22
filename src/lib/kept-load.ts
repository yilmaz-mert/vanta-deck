/**
 * A piece of code loaded once and handed to React's `use()`. The one promise
 * is kept, and `status` and `value` are set on it when it settles: `use()` then
 * reads it without suspending (documented on react.dev). A promise that is
 * merely resolved would still suspend once, and React shows what comes out of a
 * suspended place 300 ms later at the earliest.
 *
 * No React: `scripts/kept-load.test.mjs` imports this file.
 */
type Settling<T> = Promise<T> & { status?: "fulfilled" | "rejected"; value?: T; reason?: unknown };

export interface KeptLoad<T> {
  /** Ahead of use. Never rejects: a failure is forgotten, opening tries again. */
  preload: () => Promise<void>;
  /** For `use()`: the same promise until `forgetFailedLoads`. */
  open: () => Promise<T>;
}

const forgetters: (() => void)[] = [];

export function keepLoad<T>(load: () => Promise<T>): KeptLoad<T> {
  let kept: Settling<T> | null = null;
  let opened = false;

  const begin = (): Settling<T> => {
    if (kept) return kept;
    const promise: Settling<T> = load();
    kept = promise;
    promise.then(
      (value) => Object.assign(promise, { status: "fulfilled", value }),
      (reason: unknown) => {
        Object.assign(promise, { status: "rejected", reason });
        // Somebody waits for it: they must read this very failure, not start over without end.
        if (!opened && kept === promise) kept = null;
      },
    );
    return promise;
  };

  forgetters.push(() => {
    if (kept?.status !== "rejected") return;
    kept = null;
    opened = false;
  });

  return {
    preload: () => begin().then(
      () => undefined,
      () => undefined,
    ),
    open: () => {
      opened = true;
      return begin();
    },
  };
}

/** What could not be loaded may be tried again. Once the failure has been shown. */
export function forgetFailedLoads(): void {
  for (const forget of forgetters) forget();
}
