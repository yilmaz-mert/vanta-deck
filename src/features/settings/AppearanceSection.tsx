import { Check, Palette } from "lucide-react";
import { type FormEvent, type ReactNode, useState } from "react";
import {
  ACCENT_PRESETS,
  changeAppearance,
  DARK_PALETTES,
  FONT_LABELS,
  isHexColor,
  LIGHT_PALETTES,
  MODE_LABELS,
  SCALE_LABELS,
  useAppearance,
} from "@/app/appearance";
import { CARD_DENSITY_LABELS, useUiStore } from "@/app/ui-store";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { Segmented } from "@/components/ui/segmented";
import { cn } from "@/lib/utils";

export function AppearanceSection() {
  const a = useAppearance((s) => s.appearance);
  const cardDensity = useUiStore((s) => s.prefs.cardDensity);
  const setCardDensity = useUiStore((s) => s.setCardDensity);

  return (
    <Panel>
      <PanelHeader icon={Palette} title="Görünüm" />
      <div className="flex flex-col px-5 pt-1 pb-3">
        <Row label="Tema modu" hint="Sistem, Windows'un açık/koyu ayarını izler.">
          <Segmented label="Tema modu" options={MODE_LABELS} value={a.mode} onChange={(mode) => void changeAppearance({ mode })} />
        </Row>
        {a.mode === "light" ? null : (
          <Row label="Koyu palet">
            <Swatches
              label="Koyu palet"
              palettes={DARK_PALETTES}
              value={a.darkPalette}
              onChange={(darkPalette) => void changeAppearance({ darkPalette })}
            />
          </Row>
        )}
        {a.mode === "dark" ? null : (
          <Row label="Açık palet">
            <Swatches
              label="Açık palet"
              palettes={LIGHT_PALETTES}
              value={a.lightPalette}
              onChange={(lightPalette) => void changeAppearance({ lightPalette })}
            />
          </Row>
        )}
        <Row label="Vurgu rengi" hint="Butonlar, seçim ve odak halkası.">
          <AccentPicker key={a.accent ?? ""} accent={a.accent} />
        </Row>
        <Row label="Yazı tipi">
          <Segmented label="Yazı tipi" options={FONT_LABELS} value={a.font} onChange={(font) => void changeAppearance({ font })} />
        </Row>
        <Row label="Arayüz ölçeği" hint="Ana pencereyi büyütür ya da sıklaştırır; mini widget sabit kalır.">
          <Segmented label="Arayüz ölçeği" options={SCALE_LABELS} value={a.scale} onChange={(scale) => void changeAppearance({ scale })} />
        </Row>
        <Row label="Kart yoğunluğu" hint="Kütüphane ve Haberler akışındaki kart aralığını ayarlar.">
          <Segmented label="Kart yoğunluğu" options={CARD_DENSITY_LABELS} value={cardDensity} onChange={setCardDensity} />
        </Row>
      </div>
    </Panel>
  );
}

function Row({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <div className="flex flex-wrap items-center gap-x-6 gap-y-2 border-b border-hairline py-3.5 last:border-b-0">
      <div className="w-[180px] shrink-0">
        <p className="text-[13px] font-medium text-foreground">{label}</p>
        {hint ? <p className="mt-0.5 text-[12px] leading-snug text-muted-foreground">{hint}</p> : null}
      </div>
      <div className="min-w-0 flex-1">{children}</div>
    </div>
  );
}

/** Each card carries its own `data-palette`, so it previews with real tokens. */
function Swatches<T extends string>({
  label,
  palettes,
  value,
  onChange,
}: {
  label: string;
  palettes: Record<T, string>;
  value: T;
  onChange: (value: T) => void;
}) {
  return (
    <div role="group" aria-label={label} className="grid grid-cols-[repeat(auto-fill,minmax(112px,1fr))] gap-2">
      {(Object.keys(palettes) as T[]).map((key) => (
        <button
          key={key}
          type="button"
          aria-pressed={value === key}
          onClick={() => onChange(key)}
          className={cn(
            "rounded-lg border p-1 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring",
            value === key ? "border-brand" : "border-hairline hover:border-hairline-strong",
          )}
        >
          <span data-palette={key} aria-hidden className="flex h-10 items-end gap-1 rounded-md bg-canvas p-1.5">
            <span className="card-edge h-full flex-1 rounded-sm border border-card-border bg-surface p-1">
              <span className="block h-1 w-3/4 rounded-full bg-foreground" />
              <span className="mt-1 block h-1 w-1/2 rounded-full bg-faint" />
            </span>
            <span className="size-3 rounded-full bg-brand" />
            <span className="size-3 rounded-full bg-brand-alt" />
          </span>
          <span className="mt-1 flex items-center gap-1 px-0.5 text-[12px] text-foreground">
            <span className="min-w-0 flex-1 truncate">{palettes[key]}</span>
            {value === key ? <Check className="size-3.5 shrink-0 text-brand" aria-hidden /> : null}
          </span>
        </button>
      ))}
    </div>
  );
}

function AccentPicker({ accent }: { accent: string | null }) {
  const [hex, setHex] = useState(accent ?? "");
  const value = hex.trim().startsWith("#") ? hex.trim() : `#${hex.trim()}`;
  const valid = isHexColor(value);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (valid) void changeAppearance({ accent: value.toLowerCase() });
  };

  return (
    <div className="flex flex-wrap items-center gap-2">
      <Button size="sm" variant={accent === null ? "secondary" : "ghost"} aria-pressed={accent === null} onClick={() => void changeAppearance({ accent: null })}>
        Paletin rengi
      </Button>
      {ACCENT_PRESETS.map((preset) => (
        <button
          key={preset.hex}
          type="button"
          aria-label={preset.name}
          title={preset.name}
          aria-pressed={accent === preset.hex}
          onClick={() => void changeAppearance({ accent: preset.hex })}
          style={{ backgroundColor: preset.hex }}
          className={cn(
            "size-7 rounded-full border border-hairline outline-none focus-visible:ring-2 focus-visible:ring-ring",
            accent === preset.hex && "ring-2 ring-foreground ring-offset-2 ring-offset-surface",
          )}
        />
      ))}
      <form onSubmit={submit} className="ml-1 flex items-center gap-2">
        <label className="sr-only" htmlFor="accent-hex">
          Özel renk (hex)
        </label>
        <Input
          id="accent-hex"
          value={hex}
          onChange={(e) => setHex(e.target.value)}
          placeholder="#7c6cff"
          maxLength={7}
          spellCheck={false}
          autoComplete="off"
          aria-invalid={hex !== "" && !valid ? true : undefined}
          className="numeric h-8 w-[104px]"
        />
        <Button size="sm" type="submit" disabled={!valid}>
          Uygula
        </Button>
      </form>
    </div>
  );
}
