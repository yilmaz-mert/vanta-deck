import { useEffect, useState } from "react";

export interface FolderAnswer<T> {
  /** The folder this is about: another one than asked for while the new answer is on its way. */
  folder: string | null;
  value: T | null;
  error: unknown;
}

/**
 * What Rust says of `folder` (`undefined` = nothing to ask). Asked again when
 * the window comes back: the user may just have made room. The last answer
 * stays until the next one is there, so nothing flickers in between; one to
 * another question (`ask`) does not. `ask` must be the same function every time.
 */
export function useFolderAnswer<T, F extends string | null>(folder: F | undefined, ask: (folder: F) => Promise<T>): FolderAnswer<T> | null {
  const [answer, setAnswer] = useState<(FolderAnswer<T> & { ask: unknown }) | null>(null);
  useEffect(() => {
    if (folder === undefined) return;
    let gone = false;
    const read = () => {
      ask(folder).then(
        (value) => !gone && setAnswer({ ask, folder, value, error: null }),
        (error: unknown) => !gone && setAnswer({ ask, folder, value: null, error }),
      );
    };
    read();
    window.addEventListener("focus", read);
    return () => {
      gone = true;
      window.removeEventListener("focus", read);
    };
  }, [folder, ask]);
  return answer?.ask === ask ? answer : null;
}
