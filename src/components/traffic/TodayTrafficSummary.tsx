import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { cn } from "@/lib/cn";
import { formatBytes, formatBytesParts } from "@/lib/format";
import { Num } from "@/components/ui";

interface TodayTrafficSummaryProps {
  ready: boolean;
  total: number;
  download: number;
  upload: number;
  dateLabel?: string;
  asOfLabel?: string;
  previousTotal?: number | null;
}

const BYTE_UNITS: Record<string, number> = {
  B: 1,
  KB: 1024,
  MB: 1024 ** 2,
  GB: 1024 ** 3,
  TB: 1024 ** 4,
};

/**
 * Convert a display value such as "1.7 GB" back into bytes, so the headline
 * total equals the sum of the rounded parts the user actually sees.
 */
function bytesFromDisplay(formatted: string): number {
  const [value, unit] = formatted.split(" ");
  const multiplier = unit ? BYTE_UNITS[unit] : undefined;
  if (!multiplier) return 0;
  return Number(value) * multiplier;
}

function shareLabel(part: number, whole: number, t: TFunction): string {
  if (whole <= 0 || part <= 0) return "0%";
  const percent = (part / whole) * 100;
  if (percent < 1) return t("traffic.summary.share.underOne");
  if (percent > 99 && percent < 100) return t("traffic.summary.share.overNinetyNine");
  return `${Math.round(percent)}%`;
}

function deltaLabel(current: number, previous: number, t: TFunction): string | null {
  if (previous <= 0) return current > 0 ? t("traffic.summary.delta.noTrafficYesterday") : null;
  const percent = ((current - previous) / previous) * 100;
  if (Math.abs(percent) < 0.5) return t("traffic.summary.delta.unchanged");
  const sign = percent > 0 ? "+" : "−";
  return t("traffic.summary.delta.change", { sign, percent: Math.round(Math.abs(percent)) });
}

interface DirectionRowProps {
  label: string;
  value: string;
  share: string | null;
  dotClassName: string;
  alignEnd?: boolean;
}

function DirectionRow({ label, value, share, dotClassName, alignEnd = false }: DirectionRowProps) {
  return (
    <div className={cn("flex min-w-0 items-baseline gap-1.5", alignEnd && "ml-auto")}>
      <dt className="flex shrink-0 items-center gap-1.5 text-caption leading-4 text-fg-muted">
        <span
          aria-hidden="true"
          className={cn("h-1.5 w-1.5 shrink-0 rounded-[2px]", dotClassName)}
        />
        <span>{label}</span>
      </dt>
      <dd className="flex items-baseline gap-1.5 whitespace-nowrap">
        <Num className="text-display-xs leading-5 font-medium tracking-tight text-fg">{value}</Num>
        {share && <Num className="text-caption leading-4 font-normal text-fg-muted">{share}</Num>}
      </dd>
    </div>
  );
}

export function TodayTrafficSummary({
  ready,
  total,
  download,
  upload,
  dateLabel,
  asOfLabel,
  previousTotal,
}: TodayTrafficSummaryProps) {
  const { t } = useTranslation();
  const placeholder = "—";
  const downloadText = ready ? formatBytes(download) : placeholder;
  const uploadText = ready ? formatBytes(upload) : placeholder;
  const totalParts = formatBytesParts(
    ready ? bytesFromDisplay(downloadText) + bytesFromDisplay(uploadText) : 0
  );
  const showRatio = ready && total > 0;
  const downloadRatio = showRatio ? Math.min(Math.max((download / total) * 100, 0), 100) : 0;
  const uploadRatio = showRatio ? 100 - downloadRatio : 0;
  const downloadShare = showRatio ? shareLabel(download, total, t) : null;
  const uploadShare = showRatio ? shareLabel(upload, total, t) : null;
  const shareAria =
    downloadShare && uploadShare
      ? t("traffic.summary.shareAria", { downloadShare, uploadShare })
      : undefined;
  const delta = ready && previousTotal != null ? deltaLabel(total, previousTotal, t) : null;

  return (
    <section aria-label={t("traffic.summary.aria")}>
      <div className="flex flex-col gap-5 sm:flex-row sm:items-end sm:gap-9">
        <div className="min-w-0 shrink-0">
          <div className="flex min-h-4 flex-wrap items-center gap-x-2 text-caption leading-4 text-fg-muted">
            <h2 className="font-medium tracking-wide">{t("traffic.summary.today")}</h2>
            {dateLabel && (
              <>
                <span className="text-fg-muted/50" aria-hidden="true">
                  ·
                </span>
                <span className="tabular-nums">{dateLabel}</span>
              </>
            )}
            {ready && asOfLabel && (
              <>
                <span className="text-fg-muted/50" aria-hidden="true">
                  ·
                </span>
                <span className="tabular-nums">
                  {t("traffic.summary.asOf", { time: asOfLabel })}
                </span>
              </>
            )}
          </div>
          <Num
            as="p"
            className="mt-2 flex flex-wrap items-baseline gap-x-1.5 gap-y-1 tracking-tight text-fg"
          >
            {ready ? (
              <>
                <span className="text-display-lg leading-none font-semibold">
                  {totalParts.value}
                </span>
                {totalParts.unit && (
                  <span className="text-title leading-none font-medium text-fg-secondary">
                    {totalParts.unit}
                  </span>
                )}
                {delta && (
                  <span className="ml-1 font-sans text-caption leading-4 font-normal text-fg-muted">
                    {delta}
                  </span>
                )}
              </>
            ) : (
              <span className="text-display-lg leading-none font-semibold text-fg-muted">
                {placeholder}
              </span>
            )}
          </Num>
        </div>

        <span aria-hidden="true" className="hidden w-px shrink-0 self-stretch bg-line sm:block" />

        <div className="min-w-0 border-t border-line pt-4 sm:min-w-56 sm:flex-1 sm:border-t-0 sm:pt-0">
          <dl className="flex flex-wrap items-baseline justify-between gap-x-6 gap-y-1">
            <DirectionRow
              label={t("traffic.summary.download")}
              value={downloadText}
              share={downloadShare}
              dotClassName="bg-accent"
            />
            <DirectionRow
              label={t("traffic.summary.upload")}
              value={uploadText}
              share={uploadShare}
              dotClassName="bg-fg-muted/55"
              alignEnd
            />
          </dl>

          <div
            role={shareAria ? "img" : undefined}
            aria-label={shareAria}
            aria-hidden={shareAria ? undefined : true}
            className="relative mt-2.5 h-1.5 w-full overflow-hidden rounded-full bg-subtle"
          >
            {showRatio && (
              <>
                <span
                  aria-hidden="true"
                  className="absolute inset-y-0 left-0 w-full origin-left bg-accent transition-transform duration-300 ease-out motion-reduce:transition-none"
                  style={{ transform: `scaleX(${downloadRatio / 100})` }}
                />
                <span
                  aria-hidden="true"
                  className="absolute inset-y-0 right-0 w-full origin-right bg-fg-muted/55 transition-transform duration-300 ease-out motion-reduce:transition-none"
                  style={{ transform: `scaleX(${uploadRatio / 100})` }}
                />
              </>
            )}
          </div>
        </div>
      </div>
    </section>
  );
}
