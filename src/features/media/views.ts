/** The films' own warm views (`lib/warm-view.tsx`); the shell loads them ahead (`features/shell/views.ts`). */
import { warmView } from "@/lib/warm-view";

export const TitleDetailView = warmView(() => import("./TitleDetailView").then((m) => m.TitleDetailView));
