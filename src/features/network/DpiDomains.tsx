import { Ban, ChevronDown, ListPlus, type LucideIcon, Plus, ScanSearch, X } from "lucide-react";
import { type FormEvent, type ReactNode, useId, useRef, useState } from "react";
import { formatAgo } from "@/app/cloud";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { useT } from "@/i18n";
import type { DpiDomainList, DpiLearnedDomain, DpiTier } from "@/lib/tauri";
import { revealSoon } from "@/lib/reveal";
import { cn } from "@/lib/utils";
import { addDomain, editDomain, manageLearned, useDpi } from "./dpi-store";

/** The three lists, weakest claim first: learned, always handled, never touched. */
export function DomainLists({ learned, include, exclude, autoLearn }: { learned: DpiLearnedDomain[]; include: DpiDomainList; exclude: DpiDomainList; autoLearn: boolean }) {
  const t = useT().network.dpi.lists;
  return (
    <>
      <LearnedPanel learned={learned} autoLearn={autoLearn} />
      <div className="grid gap-4 @3xl:grid-cols-2">
        <TierPanel tier="include" icon={ListPlus} title={t.include.title} hint={t.include.hint} list={include} />
        <TierPanel tier="exclude" icon={Ban} title={t.exclude.title} hint={t.exclude.hint} list={exclude} />
      </div>
    </>
  );
}

function Count({ children }: { children: ReactNode }) {
  return <span className="tabular-nums text-[12px] text-faint">{children}</span>;
}

// ── Learned ───────────────────────────────────────────────────────────────

/** The list may hold 500 names: shown a page at a time. */
const PAGE = 10;

function LearnedPanel({ learned, autoLearn }: { learned: DpiLearnedDomain[]; autoLearn: boolean }) {
  const t = useT().network.dpi.lists.learned;
  const busy = useDpi((s) => s.busy !== null);
  const [shown, setShown] = useState(PAGE);
  return (
    <Panel>
      <PanelHeader icon={ScanSearch} title={t.title} aside={<Count>{learned.length}</Count>} />
      <p className="max-w-[80ch] px-5 pt-1 text-[12px] leading-relaxed text-muted-foreground">{t.hint}</p>
      {learned.length === 0 ? (
        <p className="px-5 pt-3 pb-5 text-[13px] text-faint">{autoLearn ? t.empty : t.off}</p>
      ) : (
        <ul className="px-5 pt-2 pb-3">
          {learned.slice(0, shown).map((entry) => (
            <li key={entry.domain} className="flex flex-wrap items-center gap-x-3 gap-y-1.5 border-b border-hairline py-2 last:border-b-0">
              <span className="numeric min-w-0 flex-1 basis-[180px] truncate text-[13px] text-foreground select-text" title={entry.domain}>
                {entry.domain}
              </span>
              <Badge>{t.reasons[entry.reason]}</Badge>
              <span className="tabular-nums w-28 text-right text-[12px] text-faint">{formatAgo(entry.learnedAt)}</span>
              <span className="flex items-center gap-1">
                <Button size="sm" disabled={busy} aria-label={t.promoteOne(entry.domain)} onClick={() => void manageLearned(entry.domain, "promote")}>
                  {t.promote}
                </Button>
                <Button size="sm" disabled={busy} aria-label={t.excludeOne(entry.domain)} onClick={() => void manageLearned(entry.domain, "exclude")}>
                  {t.exclude}
                </Button>
                <Button size="sm" variant="ghost" disabled={busy} aria-label={t.removeOne(entry.domain)} onClick={() => void manageLearned(entry.domain, "remove")}>
                  {t.remove}
                </Button>
              </span>
            </li>
          ))}
        </ul>
      )}
      {learned.length > shown ? (
        <Button size="sm" variant="ghost" className="mx-3 mb-3 self-start" onClick={() => setShown((n) => n + PAGE * 5)}>
          {t.more(learned.length - shown)}
        </Button>
      ) : null}
    </Panel>
  );
}

// ── The user's lists ──────────────────────────────────────────────────────

/** One of two cards of one height, whatever is in them: the list scrolls, the field below it stays put. */
function TierPanel({ tier, icon, title, hint, list }: { tier: DpiTier; icon: LucideIcon; title: string; hint: string; list: DpiDomainList }) {
  const t = useT().network.dpi.lists;
  const busy = useDpi((s) => s.busy !== null);
  const [shown, setShown] = useState(PAGE);
  const scroller = useRef<HTMLDivElement>(null);
  const on = list.builtin.reduce((sum, group) => sum + group.domains.filter((d) => d.enabled).length, 0) + list.own.length;
  return (
    <Panel className="h-[440px]">
      <PanelHeader icon={icon} title={title} aside={<Count>{on}</Count>} />
      <p className="min-h-10 shrink-0 px-5 pt-1 text-[12px] leading-relaxed text-muted-foreground">{hint}</p>
      <div ref={scroller} className="mt-2 flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto border-t border-hairline px-5 py-2">
        {list.own.length > 0 ? (
          <ul aria-label={t.own}>
            {list.own.slice(0, shown).map((domain) => (
              <li key={domain} className="flex items-center gap-2 border-b border-hairline py-1 last:border-b-0">
                <span className="numeric min-w-0 flex-1 truncate text-[13px] text-foreground select-text" title={domain}>
                  {domain}
                </span>
                <Button size="icon" variant="ghost" disabled={busy} aria-label={t.removeOwn(domain)} title={t.removeOwn(domain)} onClick={() => void editDomain(domain, tier, "remove")}>
                  <X aria-hidden />
                </Button>
              </li>
            ))}
          </ul>
        ) : null}
        {list.own.length > shown ? (
          <Button size="sm" variant="ghost" className="self-start" onClick={() => setShown((n) => n + PAGE * 5)}>
            {t.learned.more(list.own.length - shown)}
          </Button>
        ) : null}
        <div className="flex flex-col">
          {list.builtin.map((group) => (
            <BuiltinGroup key={group.id} tier={tier} id={group.id} domains={group.domains} />
          ))}
        </div>
      </div>
      <AddForm tier={tier} onAdded={() => scroller.current?.scrollTo({ top: 0 })} />
    </Panel>
  );
}

function AddForm({ tier, onAdded }: { tier: DpiTier; onAdded: () => void }) {
  const t = useT().network.dpi.lists;
  const id = useId();
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (adding || text.trim() === "") return;
    setAdding(true);
    const refused = await addDomain(text, tier);
    setAdding(false);
    setError(refused);
    if (refused !== null) return;
    setText("");
    onAdded();
  };
  return (
    <form onSubmit={(e) => void submit(e)} className="shrink-0 border-t border-hairline px-5 py-3.5">
      {/* Above the field, which stays where it is: the list makes room. */}
      {error !== null ? (
        <p id={id} role="alert" className="mb-2 text-[12px] text-destructive">
          {error}
        </p>
      ) : null}
      <div className="flex items-center gap-2">
        <Input
          aria-label={t.addLabel[tier]}
          aria-invalid={error !== null || undefined}
          aria-describedby={error !== null ? id : undefined}
          className="numeric"
          value={text}
          placeholder={t.placeholder}
          maxLength={300}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => {
            setText(e.target.value);
            setError(null);
          }}
        />
        <Button type="submit" disabled={adding || text.trim() === ""}>
          <Plus aria-hidden />
          {t.add}
        </Button>
      </div>
    </form>
  );
}

/** Names that come with the engine: folded up, each can be switched off. */
function BuiltinGroup({ tier, id, domains }: { tier: DpiTier; id: string; domains: DpiDomainList["builtin"][number]["domains"] }) {
  const t = useT().network.dpi.lists;
  const busy = useDpi((s) => s.busy !== null);
  const [open, setOpen] = useState(false);
  const panelId = useId();
  const shown = useRef<HTMLDivElement>(null);
  const on = domains.filter((d) => d.enabled).length;
  return (
    <div className="border-t border-hairline first:border-t-0">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={panelId}
        onClick={() => {
          if (!open) revealSoon(shown);
          setOpen(!open);
        }}
        className="flex h-10 w-full items-center gap-2 rounded-md text-left text-[13px] text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <ChevronDown className={cn("size-4 shrink-0 text-faint transition-transform duration-150", !open && "-rotate-90")} aria-hidden />
        <span className="min-w-0 flex-1 truncate">{t.groups[id] ?? id}</span>
        <Count>{on === domains.length ? on : `${on}/${domains.length}`}</Count>
      </button>
      {open ? (
        <div id={panelId} ref={shown} className="reveal-in pb-3 pl-6">
          <p className="mb-2 text-[12px] leading-relaxed text-faint">{t.builtinHint[tier]}</p>
          <ul className="grid gap-x-4 gap-y-1 @lg:grid-cols-2">
            {domains.map((d) => (
              <li key={d.domain}>
                <label className={cn("flex min-h-7 items-center gap-2.5 text-[13px]", busy ? "cursor-not-allowed" : "cursor-pointer", d.enabled ? "text-foreground" : "text-faint line-through")}>
                  <input type="checkbox" className="size-3.5 shrink-0 accent-brand-control" checked={d.enabled} disabled={busy} onChange={() => void editDomain(d.domain, tier, d.enabled ? "disable" : "enable")} />
                  <span className="numeric truncate" title={d.domain}>
                    {d.domain}
                  </span>
                </label>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
    </div>
  );
}
