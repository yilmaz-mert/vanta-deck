import { type ComponentType, use } from "react";
import { keepLoad } from "./kept-load";

export type WarmView<P> = ComponentType<P> & {
  /** Loads the code ahead of use; never rejects. */
  preload: () => Promise<void>;
};

/**
 * A page or dialog in a file of its own, like `React.lazy`, but one whose code
 * is already there is drawn at once. `lazy` suspends on its first render even
 * then, and the place stays empty for 300 ms. Not loaded yet, it suspends
 * like `lazy`: keep the `<Suspense>` around it.
 *
 * Make it once, at the top of a file without components (`features/<x>/views.ts`):
 * who loads it ahead and who shows it must hold the same one.
 */
export function warmView<P extends object>(load: () => Promise<ComponentType<P>>): WarmView<P> {
  const code = keepLoad(load);
  function Warm(props: P) {
    const View = use(code.open());
    return <View {...props} />;
  }
  return Object.assign(Warm, { preload: code.preload });
}
