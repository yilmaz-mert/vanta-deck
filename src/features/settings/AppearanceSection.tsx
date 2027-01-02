import { Check, Play } from "lucide-react";
import { type FormEvent, lazy, type ReactNode, Suspense, useId, useLayoutEffect, useRef, useState } from "react";
import { AccentStudio } from "./AccentStudio";
import {
  ACCENT_PRESETS,
  changeAppearance,
  DARK_PALETTES,
  FONT_LABELS,
  LIGHT_PALETTES,
  systemLocale,
  useAppearance,
} from "@/app/appearance";
import { LogoMark } from "@/components/brand/LogoMark";
import { VantaLoader } from "@/components/brand/VantaLoader";
import { LOCALE_NAMES, useT } from "@/i18n";
import { pastelFill } from "@/lib/accent-space";
import { isHexColor, paintAccent } from "@/lib/palette";
import type { DarkPalette, Language, LightPalette } from "@/lib/tauri";
import { Button } from "@/components/ui/button";
import { Panel } from "@/components/ui/panel";
import { Popover, PopoverAnchor, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Segmented } from "@/components/ui/segmented";
import { Switch } from "@/components/ui/switch";
import { cn } from "@/lib/utils";

const SplashPreview = lazy(() => import("@/features/splash/SplashPreview").then((m) => ({ default: m.SplashPreview })));

export function AppearanceSection() {
  const [previewing, setPreviewing] = useState(false);
  const a = useAppearance((s) => s.appearance);
  const m = useT();
  const t = m.settings.appearance;
  const languages: Record<Language, string> = {
    system: t.systemLanguage(LOCALE_NAMES[systemLocale]),
    tr: LOCALE_NAMES.tr,
    en: LOCALE_NAMES.en,
  };

  return (
    <Panel>
      <div className="flex flex-col px-5 pt-3 pb-3">
        <Row id="language" label={t.language} hint={t.languageHint}>
          <Segmented label={t.language} options={languages} value={a.language} onChange={(language) => void changeAppearance({ language })} />
        </Row>
        <Row id="theme" label={t.themeMode} hint={t.themeModeHint}>
          <Segmented label={t.themeMode} options={t.modes} value={a.mode} onChange={(mode) => void changeAppearance({ mode })} />
        </Row>
        {a.mode === "light" ? null : (
          <Row id="palette" label={t.darkPalette}>
            <Swatches
              label={t.darkPalette}
              palettes={DARK_PALETTES}
              meanings={t.paletteMeanings}
              value={a.darkPalette}
              onChange={(darkPalette) => void changeAppearance({ darkPalette })}
            />
          </Row>
        )}
        {a.mode === "dark" ? null : (
          <Row id="palette" label={t.lightPalette}>
            <Swatches
              label={t.lightPalette}
              palettes={LIGHT_PALETTES}
              meanings={t.paletteMeanings}
              light
              value={a.lightPalette}
              onChange={(lightPalette) => void changeAppearance({ lightPalette })}
            />
          </Row>
        )}
        <Row id="accent" label={t.accent} hint={t.accentHint}>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(290px,1fr))] gap-x-6 gap-y-5">
            {a.mode === "light" ? null : (
              <AccentCard theme="dark" palette={a.darkPalette} accent={a.accentDark} onChange={(accentDark) => void changeAppearance({ accentDark })} />
            )}
            {a.mode === "dark" ? null : (
              <AccentCard theme="light" palette={a.lightPalette} accent={a.accentLight} onChange={(accentLight) => void changeAppearance({ accentLight })} />
            )}
          </div>
        </Row>
        <Row id="paper" label={t.paper} hint={t.paperHint}>
          <Switch aria-label={t.paper} checked={a.paperTexture} disabled={a.mode === "dark"} onCheckedChange={(paperTexture) => void changeAppearance({ paperTexture })} />
        </Row>
        <Row id="font" label={t.font}>
          <Segmented label={t.font} options={FONT_LABELS} value={a.font} onChange={(font) => void changeAppearance({ font })} />
        </Row>
        <Row id="scale" label={t.scale} hint={t.scaleHint}>
          <Segmented label={t.scale} options={t.scales} value={a.scale} onChange={(scale) => void changeAppearance({ scale })} />
        </Row>
        <Row id="ink" label={t.ink} hint={t.inkHint}>
          <div className="flex flex-wrap items-center gap-4">
            <Segmented label={t.ink} options={t.inks} value={a.ink} onChange={(ink) => void changeAppearance({ ink })} />
            <div aria-hidden className="flex items-center gap-3">
              <LogoMark size={28} />
              <VantaLoader size={24} />
            </div>
          </div>
        </Row>
        <Row id="splash" label={t.splash} hint={t.splashHint}>
          <div className="flex items-center gap-4">
            <Switch aria-label={t.splash} checked={a.splash} onCheckedChange={(splash) => void changeAppearance({ splash })} />
            <Button size="sm" title={t.splashPreviewHint} onClick={() => setPreviewing(true)}>
              <Play aria-hidden />
              {t.splashPreview}
            </Button>
          </div>
        </Row>
        <Row id="splash-finish" label={t.splashFinish} hint={t.splashFinishHint}>
          <Segmented
            label={t.splashFinish}
            options={t.splashFinishes}
            value={a.splashFinish}
            disabled={!a.splash}
            onChange={(splashFinish) => void changeAppearance({ splashFinish })}
          />
        </Row>
      </div>
      <Suspense fallback={null}>{previewing ? <SplashPreview finish={a.splashFinish} onOpenChange={setPreviewing} /> : null}</Suspense>
    </Panel>
  );
}

function Row({ id, label, hint, children }: { id: string; label: string; hint?: string; children: ReactNode }) {
  return (
    <div data-setting={id} className="flex flex-wrap items-center gap-x-6 gap-y-2 border-b border-hairline py-3.5 last:border-b-0">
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
  meanings,
  light = false,
  value,
  onChange,
}: {
  label: string;
  palettes: Record<T, string>;
  /** What a Japanese name means, in the interface language: the tooltip. */
  meanings: Partial<Record<string, string>>;
  /** Light palettes: their accent is pastel. */
  light?: boolean;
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
          title={meanings[key] ? `${palettes[key]} · ${meanings[key]}` : palettes[key]}
          onClick={() => onChange(key)}
          className={cn(
            "relative rounded-lg border p-1 text-left outline-none focus-visible:ring-2 focus-visible:ring-ring",
            value === key ? "border-brand" : "border-hairline hover:border-hairline-strong",
          )}
        >
          <span data-palette={key} aria-hidden className="flex h-10 items-end gap-1 rounded-[5px] bg-canvas p-1.5">
            <span className="card-edge h-full flex-1 rounded-[3px] border border-card-border bg-surface p-1">
              <span className="block h-1 w-3/4 rounded-full bg-foreground" />
              <span className="mt-1 block h-1 w-1/2 rounded-full bg-faint" />
            </span>
            {/* Pastel: the soft fill is what tells them apart; the ink beside the second colour would barely show it. */}
            <span className={cn("size-3 rounded-full", light ? "bg-brand-strong" : "bg-brand")} />
            <span className="size-3 rounded-full bg-brand-alt" />
          </span>
          {/* The tick sits in the preview's free corner, so the whole name fits under it. */}
          {value === key ? <Check className={cn("absolute top-2.5 right-2.5 size-3.5", light ? "text-brand-strong" : "text-brand")} aria-hidden /> : null}
          <span className="mt-1 block truncate px-0.5 text-[12px] text-foreground">
            {palettes[key]}
          </span>
        </button>
      ))}
    </div>
  );
}

interface AccentProps {
  theme: "dark" | "light";
  accent: string | null;
  onChange: (accent: string | null) => void;
}

/** One theme's accent: what it looks like on that theme's palette, then the choice. */
function AccentCard({ theme, palette, accent, onChange }: AccentProps & { palette: DarkPalette | LightPalette }) {
  const t = useT().settings.appearance;
  return (
    <div role="group" aria-label={t.accentFor[theme]} className="flex min-w-0 flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-[12px] font-medium text-muted-foreground">{t.accentFor[theme]}</span>
        <AccentPreview theme={theme} palette={palette} accent={accent} />
      </div>
      <AccentPicker key={accent ?? ""} theme={theme} palette={palette} accent={accent} onChange={onChange} />
    </div>
  );
}

/** The app's own button, switch and link colour on the palette, also while the other theme is showing. */
function AccentPreview({
  theme,
  palette,
  accent,
}: {
  theme: "dark" | "light";
  palette: DarkPalette | LightPalette;
  accent: string | null;
}) {
  const t = useT().settings.appearance.preview;
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    // Reads the palette's second colour too: a picked accent is set apart from it.
    if (ref.current) paintAccent(ref.current, accent, theme === "dark");
  }, [accent, theme, palette]);
  return (
    <div ref={ref} data-palette={palette} inert aria-hidden className="flex items-center gap-3 rounded-lg border border-card-border bg-surface p-2.5">
      <Button size="sm" variant="primary">
        {t.button}
      </Button>
      <Switch checked onCheckedChange={() => {}} />
      <span className="text-[13px] font-medium text-brand">{t.link}</span>
    </div>
  );
}

/** Presets, a hex field, and its swatch opening the picker (`AccentStudio`) on the card's palette. */
function AccentPicker({ theme, palette, accent, onChange }: AccentProps & { palette: DarkPalette | LightPalette }) {
  const t = useT().settings.appearance;
  const id = useId();
  const [open, setOpen] = useState(false);
  const [hex, setHex] = useState(accent ?? "");
  // Not wrong while it is still being typed.
  const [typing, setTyping] = useState(false);
  const value = hex.trim().startsWith("#") ? hex.trim() : `#${hex.trim()}`;
  const valid = isHexColor(value);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (valid) onChange(value.toLowerCase());
  };
  const paletteName = theme === "dark" ? DARK_PALETTES[palette as DarkPalette] : LIGHT_PALETTES[palette as LightPalette];
  // A light palette paints every accent pastel: a swatch shows the button it becomes, not the raw colour.
  const shown = (hex: string) => (theme === "light" ? pastelFill(hex) : hex);

  return (
    <div className="flex flex-wrap items-center gap-2">
      <Button size="sm" variant={accent === null ? "secondary" : "ghost"} aria-pressed={accent === null} onClick={() => onChange(null)}>
        {t.paletteAccent}
      </Button>
      {ACCENT_PRESETS.map((preset) => (
        <button
          key={preset.id}
          type="button"
          aria-label={t.accents[preset.id]}
          title={t.accents[preset.id]}
          aria-pressed={accent === preset[theme]}
          onClick={() => onChange(preset[theme])}
          style={{ backgroundColor: shown(preset[theme]) }}
          className={cn(
            "size-7 rounded-full border border-hairline outline-none focus-visible:ring-2 focus-visible:ring-ring",
            accent === preset[theme] && "ring-2 ring-foreground ring-offset-2 ring-offset-surface",
          )}
        />
      ))}
      <form onSubmit={submit} className="flex items-center gap-2">
        {/* Modal: the list under it does not scroll while it is open, so it stays beside its field. */}
        <Popover modal open={open} onOpenChange={setOpen}>
          <PopoverAnchor asChild>
            <div className="flex h-8 w-[128px] items-center gap-1.5 rounded-lg border border-input bg-field pr-1 pl-1 transition-[border-color] duration-150 focus-within:border-brand hover:border-field-border-hover has-[[aria-invalid=true]]:border-destructive">
              <PopoverTrigger asChild>
                <button
                  type="button"
                  data-accent-trigger={theme}
                  aria-label={t.picker.open}
                  title={t.picker.open}
                  className="relative size-6 shrink-0 overflow-hidden rounded-sm border border-hairline outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  style={{ backgroundColor: valid ? shown(value) : accent ? shown(accent) : undefined }}
                >
                  {valid || accent ? null : <span aria-hidden className="absolute inset-0 bg-hatch" />}
                </button>
              </PopoverTrigger>
              <label className="sr-only" htmlFor={id}>
                {t.customAccent}
              </label>
              <input
                id={id}
                value={hex}
                onChange={(e) => {
                  setTyping(true);
                  setHex(e.target.value);
                }}
                onBlur={() => setTyping(false)}
                placeholder="#5c9ac4"
                maxLength={7}
                spellCheck={false}
                autoComplete="off"
                aria-invalid={hex !== "" && !valid && (!typing || hex.trim().length >= 7) ? true : undefined}
                className="numeric h-full min-w-0 flex-1 bg-transparent text-[13px] text-foreground outline-none select-text placeholder:text-faint"
              />
            </div>
          </PopoverAnchor>
          <PopoverContent>
            <AccentStudio
              theme={theme}
              palette={palette}
              paletteName={paletteName}
              accent={valid ? value.toLowerCase() : accent}
              onCancel={() => setOpen(false)}
              onApply={(picked) => {
                setOpen(false);
                onChange(picked);
              }}
            />
          </PopoverContent>
        </Popover>
        <Button size="sm" type="submit" disabled={!valid}>
          {t.apply}
        </Button>
      </form>
    </div>
  );
}
