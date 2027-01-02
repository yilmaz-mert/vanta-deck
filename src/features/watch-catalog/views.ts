/** The watch catalog's own warm view (`lib/warm-view.tsx`); the shell loads it ahead (`features/shell/views.ts`). */
import { warmView } from "@/lib/warm-view";

export const EntryDetailView = warmView(() => import("./EntryDetailView").then((m) => m.EntryDetailView));
