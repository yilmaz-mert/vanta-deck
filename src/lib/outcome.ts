/**
 * Running an action that may fail. Pure: no Tauri or React import, so
 * `pnpm test` loads it (`scripts/outcome.test.mjs`).
 *
 * A Rust command without a result (`AppResult<()>`) answers `null`. Success
 * must therefore never be read from the value: an action without a result is
 * asked for with [`succeeded`], one with a result with [`valueOr`], whose type
 * refuses `void`.
 */

/** `true` once `action` finished; `onError` got the reason otherwise. */
export async function succeeded(action: () => Promise<unknown>, onError: (error: unknown) => void): Promise<boolean> {
  try {
    await action();
    return true;
  } catch (e) {
    onError(e);
    return false;
  }
}

/** The action's result, or `null` after `onError` got the reason. */
export async function valueOr<T extends object>(action: () => Promise<T>, onError: (error: unknown) => void): Promise<T | null> {
  try {
    return await action();
  } catch (e) {
    onError(e);
    return null;
  }
}
