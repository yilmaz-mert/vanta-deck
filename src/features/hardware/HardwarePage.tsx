import { Fan } from "lucide-react";
import { useEffect } from "react";
import { loadServices, useServices } from "@/app/network-services";
import { PageHeader } from "@/components/ui/page-header";
import { useT } from "@/i18n";
import { ServiceCard } from "./ServiceCard";

/** Donanım & Fanlar: what the fan service is and whether it is installed. */
export function HardwarePage() {
  const m = useT();
  const fan = useServices((s) => s.services?.fan ?? null);

  useEffect(() => {
    void loadServices();
  }, []);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <PageHeader title={m.shell.pages.hardware} description={m.hardware.description} />
      <ServiceCard icon={Fan} copy={m.hardware.intro} status={fan} />
    </div>
  );
}
