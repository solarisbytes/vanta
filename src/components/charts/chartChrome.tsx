import { useTranslation } from "react-i18next";
import { FOCUS_RING_INSET_CLASS, Num } from "@/components/ui";
import { cn } from "@/lib/cn";
import { formatBytes } from "@/lib/format";

export const CHART_HIT_BUTTON_CLASS = cn(
  "h-full min-w-0 flex-1 cursor-pointer transition-colors focus-visible:bg-subtle/40",
  FOCUS_RING_INSET_CLASS
);

export interface ChartLegend {
  label: string;
  /** Swatch classes, e.g. "rounded-full bg-accent". */
  swatchClassName: string;
}

export function ChartHeader({
  hasData,
  peak,
  readout,
  legends,
}: {
  hasData: boolean;
  peak: number;
  readout: string;
  legends: ChartLegend[];
}) {
  const { t } = useTranslation();
  return (
    <div className="flex min-h-4 flex-wrap items-center justify-between gap-2 text-caption text-fg-secondary">
      <div className="flex items-center gap-4">
        {legends.map((legend) => (
          <span key={legend.label} className="flex items-center gap-1.5">
            <span className={cn("h-1.5 w-1.5", legend.swatchClassName)} aria-hidden="true" />
            {legend.label}
          </span>
        ))}
      </div>
      <Num as="div" className="flex min-w-0 items-center gap-2.5 text-fg-secondary">
        {hasData && (
          <span className="shrink-0 text-fg-muted">
            {t("traffic.chart.peak")} <span className="text-fg-secondary">{formatBytes(peak)}</span>
          </span>
        )}
        <span className="min-w-0 truncate">{readout}</span>
      </Num>
    </div>
  );
}

/** Dashed horizontal guides shared by every chart. */
export function ChartGridLines() {
  const lines = ["top-0 border-line", "top-1/2 border-line/70", "top-full border-line-strong/70"];
  return (
    <>
      {lines.map((line) => (
        <span
          key={line}
          aria-hidden="true"
          className={cn("pointer-events-none absolute inset-x-0 border-t border-dashed", line)}
        />
      ))}
    </>
  );
}

export function ChartCrosshair({ leftPct }: { leftPct: number }) {
  return (
    <span
      aria-hidden="true"
      className="pointer-events-none absolute top-0 bottom-0 w-px -translate-x-1/2 bg-line-strong/70"
      style={{ left: `${leftPct}%` }}
    />
  );
}

export function ChartActiveDot({
  leftPct,
  topPct,
  tone,
}: {
  leftPct: number;
  topPct: number;
  tone: "accent" | "muted";
}) {
  return (
    <span
      aria-hidden="true"
      className={cn(
        "pointer-events-none absolute h-[7px] w-[7px] -translate-x-1/2 -translate-y-1/2 rounded-full border-[1.5px] bg-card",
        tone === "accent" ? "border-accent" : "border-fg-muted"
      )}
      style={{ left: `${leftPct}%`, top: `${topPct}%` }}
    />
  );
}

export function ChartEmptyOverlay({ text }: { text: string }) {
  return (
    <div className="pointer-events-none absolute inset-0 flex items-center justify-center text-xs text-fg-muted">
      {text}
    </div>
  );
}
