import { Boxes, CircleDashed, ListChecks } from "lucide-react";
import { PLANNED_MODULES, type PlannedPageId } from "@/app/navigation";
import { Badge } from "@/components/ui/badge";
import { PageHeader } from "@/components/ui/page-header";
import { Panel, PanelHeader } from "@/components/ui/panel";

/** Shared preview for Faz 2/3 modules: what's coming and how it fits the architecture. */
export function PlannedModulePage({ moduleId }: { moduleId: PlannedPageId }) {
  const module = PLANNED_MODULES[moduleId];

  return (
    <>
      <PageHeader
        title={module.title}
        description={module.summary}
        meta={
          <>
            <Badge tone="neutral">Faz {module.phase}</Badge>
            <Badge tone="planned">Planlı</Badge>
          </>
        }
      />

      <div className="mt-7 grid grid-cols-12 gap-3">
        <Panel className="col-span-12 @3xl:col-span-7">
          <PanelHeader icon={ListChecks} title="Neler gelecek" />
          <ul className="flex flex-col gap-3 px-5 pt-2 pb-5">
            {module.capabilities.map((item) => (
              <li key={item} className="flex gap-3 text-[13px] leading-relaxed text-muted-foreground">
                <CircleDashed className="mt-[3px] size-4 shrink-0 text-faint" strokeWidth={1.75} aria-hidden />
                {item}
              </li>
            ))}
          </ul>
        </Panel>

        <Panel className="col-span-12 @3xl:col-span-5">
          <PanelHeader icon={Boxes} title="Mimari notlar" />
          <ul className="flex flex-col gap-3 px-5 pt-2 pb-5">
            {module.architecture.map((note) => (
              <li key={note} className="border-l border-hairline-strong pl-3 text-[13px] leading-relaxed text-muted-foreground">
                {note}
              </li>
            ))}
          </ul>
        </Panel>
      </div>

      <p className="mt-6 text-[12px] text-faint">Bu modül Faz 1 tamamlandıktan sonra geliştirilecek.</p>
    </>
  );
}
