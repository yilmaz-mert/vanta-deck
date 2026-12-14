import { ArrowDown, ArrowUp, Activity } from "lucide-react";
import { formatSize, useTorrents } from "@/app/torrents";
import { Panel, PanelHeader } from "@/components/ui/panel";
import { cn } from "@/lib/utils";
import { formatSpeed } from "@/lib/format";
import { areaPath, chartPoints, HISTORY_SECONDS, linePath, niceMax, peaks } from "@/lib/speed-history";

const WIDTH = 600;
const HEIGHT = 120;

/**
 * The last 60 seconds of download (↓) and upload (↑) speed as a pure-SVG
 * sparkline: the download line has a soft gradient fill in the theme accent,
 * the upload line is a thin second colour. One sample per progress event
 * (about every second); no chart library. `paused` (nothing is transferring
 * but torrents are still listed) keeps the card's height and shows it muted,
 * so pausing never makes the page below jump.
 */
export function SpeedChart({ paused = false }: { paused?: boolean }) {
  const history = useTorrents((s) => s.history);
  const session = useTorrents((s) => s.session);

  const down = history.map((s) => s.down);
  const up = history.map((s) => s.up);
  const peak = peaks(history);
  const max = niceMax(Math.max(peak.down, peak.up));
  const now = history[history.length - 1] ?? { down: 0, up: 0 };
  const downPoints = chartPoints(down, WIDTH, HEIGHT, max);
  const upPoints = chartPoints(up, WIDTH, HEIGHT, max);

  return (
    <Panel className="mt-5">
      <PanelHeader
        icon={Activity}
        title={`Canlı hız · son ${HISTORY_SECONDS} sn`}
        aside={paused ? <span className="rounded-md border border-hairline bg-elevated px-2 py-0.5 text-[11px] font-medium text-muted-foreground">Duraklatıldı</span> : null}
      />
      <div className={cn("px-5 pt-1 pb-4 transition-opacity duration-200", paused && "opacity-55")}>
        <div className="flex flex-wrap items-end gap-x-8 gap-y-2">
          <div>
            <p className="flex items-center gap-1.5 text-[12px] text-faint">
              <ArrowDown className="size-3.5 text-brand" aria-hidden />
              İndirme
            </p>
            <p className="numeric mt-0.5 text-[24px] leading-none font-semibold tracking-[-0.02em] text-foreground">{formatSpeed(now.down)}</p>
            <p className="numeric mt-1 text-[12px] text-muted-foreground">tepe {formatSpeed(peak.down)}</p>
          </div>
          <div>
            <p className="flex items-center gap-1.5 text-[12px] text-faint">
              <ArrowUp className="size-3.5 text-brand-alt" aria-hidden />
              Gönderme
            </p>
            <p className="numeric mt-0.5 text-[24px] leading-none font-semibold tracking-[-0.02em] text-foreground">{formatSpeed(now.up)}</p>
            <p className="numeric mt-1 text-[12px] text-muted-foreground">tepe {formatSpeed(peak.up)}</p>
          </div>
          <p className="numeric ml-auto text-[12px] text-muted-foreground">
            Bu oturum: <span className="text-foreground">{formatSize(session.bytes)}</span> indirildi
            {session.completed > 0 ? (
              <>
                {" · "}
                <span className="text-foreground">{session.completed}</span> tamamlandı
              </>
            ) : null}
          </p>
        </div>

        <div className="relative mt-4">
          <svg
            viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
            preserveAspectRatio="none"
            role="img"
            aria-label={`Son ${HISTORY_SECONDS} saniye: indirme ${formatSpeed(now.down)}, gönderme ${formatSpeed(now.up)}, tepe indirme ${formatSpeed(peak.down)}`}
            className="h-[120px] w-full overflow-visible rounded-lg bg-canvas/40 text-brand"
          >
            <defs>
              <linearGradient id="speed-fill" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stopColor="currentColor" stopOpacity="0.38" />
                <stop offset="1" stopColor="currentColor" stopOpacity="0" />
              </linearGradient>
            </defs>
            {[0.25, 0.5, 0.75].map((f) => (
              <line key={f} x1="0" x2={WIDTH} y1={HEIGHT * f} y2={HEIGHT * f} stroke="var(--color-hairline)" strokeWidth="1" vectorEffect="non-scaling-stroke" />
            ))}
            {downPoints.length > 1 ? (
              <>
                <path d={areaPath(downPoints, HEIGHT)} fill="url(#speed-fill)" />
                <path d={linePath(downPoints)} fill="none" stroke="currentColor" strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" vectorEffect="non-scaling-stroke" />
              </>
            ) : null}
            {upPoints.length > 1 ? (
              <path
                d={linePath(upPoints)}
                fill="none"
                stroke="var(--color-brand-alt)"
                strokeWidth="1.5"
                strokeLinejoin="round"
                strokeLinecap="round"
                vectorEffect="non-scaling-stroke"
              />
            ) : null}
          </svg>
          <span className="numeric pointer-events-none absolute top-1.5 left-2 text-[11px] text-faint">{formatSpeed(max)}</span>
          <span className="numeric pointer-events-none absolute bottom-1.5 left-2 text-[11px] text-faint">0</span>
        </div>
        <div aria-hidden className="numeric mt-1.5 flex justify-between text-[11px] text-faint">
          <span>{history.length < HISTORY_SECONDS ? "0 sn" : `−${HISTORY_SECONDS} sn`}</span>
          <span>{history.length < HISTORY_SECONDS ? `${HISTORY_SECONDS} sn` : "şimdi"}</span>
        </div>
      </div>
    </Panel>
  );
}
