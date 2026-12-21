import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import type { TFunction } from "i18next";
import { Trans, useTranslation } from "react-i18next";
import { TodayTrafficSummary } from "@/components/traffic/TodayTrafficSummary";
import { TrafficBreakdown } from "@/components/traffic/TrafficBreakdown";
import { UsageTrendChart, type UsageTrendPoint } from "@/components/traffic/UsageTrendChart";
import { UsageLineChart } from "@/components/traffic/UsageLineChart";
import {
  Button,
  DatePicker,
  Icon,
  InlineAlert,
  Num,
  PageContainer,
  PageHeader,
  SectionLabel,
  SegmentedControl,
  TextButton,
  Toolbar,
  ToolbarGroup,
} from "@/components/ui";
import { usePolledResource } from "@/hooks/usePolledResource";
import { cn } from "@/lib/cn";
import { localDateKey } from "@/lib/date";
import { formatBytes } from "@/lib/format";
import { getTrafficQuarters, getTrafficStats } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { TrafficDay, TrafficQuarter } from "@/types/vanta";

type RangeId = "7" | "30";
type DimensionId = "host" | "egress" | "rule" | "process";

const RANGE_OPTIONS: Array<{
  id: RangeId;
  labelKey: "traffic.range.days7" | "traffic.range.days30";
}> = [
  { id: "7", labelKey: "traffic.range.days7" },
  { id: "30", labelKey: "traffic.range.days30" },
];

const DIMENSION_OPTIONS: Array<{
  id: DimensionId;
  labelKey:
    | "traffic.dimension.host"
    | "traffic.dimension.egress"
    | "traffic.dimension.rule"
    | "traffic.dimension.process";
}> = [
  { id: "host", labelKey: "traffic.dimension.host" },
  { id: "egress", labelKey: "traffic.dimension.egress" },
  { id: "rule", labelKey: "traffic.dimension.rule" },
  { id: "process", labelKey: "traffic.dimension.process" },
];

const QUARTER_TICKS = new Set([0, 4 * 60, 8 * 60, 12 * 60, 16 * 60, 20 * 60]);

function shiftDay(day: string, delta: number): string {
  const [year, month, date] = day.split("-").map(Number);
  return localDateKey(new Date(year, month - 1, date + delta));
}

function monthDay(day: string, t: TFunction): string {
  const [, month, date] = day.split("-");
  if (!month || !date) return day;
  return t("traffic.date.monthDay", { month: Number(month), date: Number(date) });
}

function slashDay(day: string): string {
  const [, month, date] = day.split("-");
  if (!month || !date) return day;
  return `${Number(month)}/${Number(date)}`;
}

function dailyTicks(length: number): Set<number> {
  if (length <= 10) return new Set(Array.from({ length }, (_, index) => index));
  const maxTicks = 6;
  const step = Math.ceil((length - 1) / (maxTicks - 1));
  const ticks = new Set<number>();
  for (let index = length - 1; index >= 0; index -= step) ticks.add(index);
  if (!ticks.has(0) && Math.min(...ticks) >= Math.ceil(step / 2)) ticks.add(0);
  return ticks;
}

function dailyPoints(days: TrafficDay[], t: TFunction): UsageTrendPoint[] {
  const ticks = dailyTicks(days.length);
  return days.map((day, index) => ({
    key: day.day,
    axisLabel: ticks.has(index) ? slashDay(day.day) : "",
    title: monthDay(day.day, t),
    upload: day.upload,
    download: day.download,
  }));
}

function clockLabel(totalMinutes: number): string {
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  return `${String(hours).padStart(2, "0")}:${String(minutes).padStart(2, "0")}`;
}

function quarterPoints(quarters: TrafficQuarter[], dateLabel: string): UsageTrendPoint[] {
  return quarters.map((item) => {
    return {
      key: `quarter-${item.startMinute}`,
      axisLabel: QUARTER_TICKS.has(item.startMinute) ? clockLabel(item.startMinute) : "",
      title: `${dateLabel} ${clockLabel(item.startMinute)}–${clockLabel(item.startMinute + 15)}`,
      upload: item.upload,
      download: item.download,
    };
  });
}

function currentQuarterCount(): number {
  const now = new Date();
  return Math.floor((now.getHours() * 60 + now.getMinutes()) / 15) + 1;
}

export function TrafficPage() {
  const { t } = useTranslation();
  const openSettingsSection = useAppStore((s) => s.openSettingsSection);
  const [range, setRange] = useState<RangeId>("7");
  const [dimension, setDimension] = useState<DimensionId>("host");
  const [selectedDay, setSelectedDay] = useState<string | null>(null);
  const [chartDirection, setChartDirection] = useState<"forward" | "back">("forward");
  const {
    data: stats,
    error,
    updatedAt: statsUpdatedAt,
  } = usePolledResource(() => getTrafficStats(Number(range)), 5000, [range]);
  const { data: quarters, error: quartersError } = usePolledResource(
    () => getTrafficQuarters(selectedDay!),
    5000,
    [selectedDay],
    { enabled: selectedDay !== null }
  );
  const todayKey = localDateKey(new Date());
  const trendSectionRef = useRef<HTMLElement>(null);
  const backButtonRef = useRef<HTMLButtonElement>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const pendingFocusRef = useRef<{ kind: "detail" } | { kind: "chart"; day: string } | null>(null);

  // The bar that opens the day view disappears with it. Move focus to the
  // back button on the way in, and back to the same day on the way out.
  useEffect(() => {
    const pending = pendingFocusRef.current;
    if (!pending) return;
    if (pending.kind === "detail") {
      if (!selectedDay) return;
      backButtonRef.current?.focus();
      pendingFocusRef.current = null;
      return;
    }
    if (selectedDay) return;
    const dayButton = Array.from(
      trendSectionRef.current?.querySelectorAll<HTMLButtonElement>("button[data-usage-day]") ?? []
    ).find((button) => button.dataset.usageDay === pending.day);
    (dayButton ?? headingRef.current)?.focus();
    pendingFocusRef.current = null;
  }, [selectedDay]);

  const chartReady = selectedDay ? Boolean(quarters) : Boolean(stats);
  const today = stats?.days[stats.days.length - 1];
  const yesterday = stats && stats.days.length > 1 ? stats.days[stats.days.length - 2] : undefined;
  const todayTotal = today ? today.upload + today.download : 0;
  const statsUpdatedAtDate = statsUpdatedAt ? new Date(statsUpdatedAt) : null;
  const statsUpdatedAtLabel = statsUpdatedAtDate
    ? `${String(statsUpdatedAtDate.getHours()).padStart(2, "0")}:${String(
        statsUpdatedAtDate.getMinutes()
      ).padStart(2, "0")}`
    : undefined;
  const rangeTotal = stats ? stats.totalUpload + stats.totalDownload : 0;
  const quartersTotal = quarters ? quarters.totalUpload + quarters.totalDownload : 0;

  const handleRangeChange = (next: RangeId) => {
    if (next === range) return;
    setRange(next);
  };

  const chooseDay = (next: string) => {
    if (!next || next > todayKey || next === selectedDay) return;
    setSelectedDay(next);
  };

  const handleSelectDay = (point: UsageTrendPoint) => {
    if (point.key > todayKey) return;
    pendingFocusRef.current = { kind: "detail" };
    setChartDirection("forward");
    chooseDay(point.key);
  };

  const returnToOverview = () => {
    if (!selectedDay) return;
    pendingFocusRef.current = { kind: "chart", day: selectedDay };
    setChartDirection("back");
    setSelectedDay(null);
  };

  const handleSectionKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key !== "Escape" || !selectedDay) return;
    event.preventDefault();
    returnToOverview();
  };

  return (
    <PageContainer className="pb-6">
      <PageHeader title={t("traffic.pageTitle")} />

      {error && <InlineAlert className="mb-3">{t("traffic.loadError", { error })}</InlineAlert>}

      <div className="space-y-8">
        <TodayTrafficSummary
          ready={stats !== null}
          total={todayTotal}
          download={today?.download ?? 0}
          upload={today?.upload ?? 0}
          dateLabel={today ? monthDay(today.day, t) : undefined}
          asOfLabel={statsUpdatedAtLabel}
          previousTotal={yesterday ? yesterday.upload + yesterday.download : null}
        />

        <section
          ref={trendSectionRef}
          aria-label={t("traffic.trend.title")}
          className="border-t border-line pt-5"
          onKeyDown={handleSectionKeyDown}
        >
          <Toolbar className="mb-3">
            <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
              {selectedDay && (
                <Button
                  ref={backButtonRef}
                  variant="ghost"
                  size="sm"
                  className="-ml-2 px-2 text-caption"
                  aria-label={t("traffic.trend.backAria", { range })}
                  onClick={returnToOverview}
                >
                  <Icon icon={ChevronLeft} />
                  {t("traffic.trend.back", { range })}
                </Button>
              )}
              <h2
                ref={headingRef}
                tabIndex={-1}
                className="text-caption font-medium tracking-wide text-fg-muted outline-none"
              >
                {t("traffic.trend.title")}
              </h2>
              {selectedDay && (
                <>
                  <span className="text-caption text-fg-muted" aria-hidden="true">
                    /
                  </span>
                  <span aria-live="polite" className="text-caption text-fg-secondary">
                    {t("traffic.trend.dayMeta", { date: monthDay(selectedDay, t) })}
                  </span>
                </>
              )}
            </div>
            <ToolbarGroup className="gap-1.5">
              <span className="mr-2 text-caption text-fg-secondary">
                {t("traffic.trend.total")}{" "}
                <Num className="text-fg">
                  {selectedDay
                    ? quarters
                      ? formatBytes(quartersTotal)
                      : "—"
                    : stats
                      ? formatBytes(rangeTotal)
                      : "—"}
                </Num>
              </span>
              {selectedDay ? (
                <>
                  <Button
                    variant="ghost"
                    size="icon"
                    aria-label={t("traffic.trend.previousDay")}
                    title={t("traffic.trend.previousDay")}
                    onClick={() => chooseDay(shiftDay(selectedDay, -1))}
                  >
                    <Icon icon={ChevronLeft} size="md" />
                  </Button>
                  <DatePicker
                    ariaLabel={t("traffic.trend.selectDate")}
                    value={selectedDay}
                    max={todayKey}
                    onChange={chooseDay}
                  />
                  <Button
                    variant="ghost"
                    size="icon"
                    aria-label={t("traffic.trend.nextDay")}
                    title={t("traffic.trend.nextDay")}
                    disabled={selectedDay >= todayKey}
                    onClick={() => chooseDay(shiftDay(selectedDay, 1))}
                  >
                    <Icon icon={ChevronRight} size="md" />
                  </Button>
                  {selectedDay !== todayKey && (
                    <Button
                      variant="ghost"
                      size="sm"
                      className="px-2 text-caption"
                      onClick={() => chooseDay(todayKey)}
                    >
                      {t("traffic.trend.today")}
                    </Button>
                  )}
                </>
              ) : (
                <SegmentedControl
                  value={range}
                  options={RANGE_OPTIONS.map((option) => ({
                    id: option.id,
                    label: t(option.labelKey),
                  }))}
                  onChange={handleRangeChange}
                  ariaLabel={t("traffic.range.aria")}
                />
              )}
            </ToolbarGroup>
          </Toolbar>

          <div
            key={selectedDay ? "detail" : "overview"}
            className={cn(chartDirection === "forward" ? "view-enter-forward" : "view-enter-back")}
          >
            <div
              key={chartReady ? "ready" : "loading"}
              className={chartReady ? "chart-fade-in" : undefined}
            >
              {selectedDay ? (
                quarters ? (
                  <UsageLineChart
                    points={quarterPoints(quarters.quarters, monthDay(quarters.day, t))}
                    visibleCount={selectedDay === todayKey ? currentQuarterCount() : undefined}
                    ariaLabel={t("traffic.lineChart.aria")}
                    idleHint={t("traffic.lineChart.idleHint")}
                    emptyText={t("traffic.lineChart.empty")}
                  />
                ) : quartersError ? (
                  <div className="flex h-[204px] items-center justify-center rounded-md border border-line text-xs text-fg-muted">
                    {t("traffic.trend.loadFailedRetry")}
                  </div>
                ) : (
                  <div className="h-[204px] animate-pulse rounded-md bg-subtle/50" />
                )
              ) : stats ? (
                <UsageTrendChart
                  points={dailyPoints(stats.days, t)}
                  ariaLabel={t("traffic.trendChart.aria")}
                  idleHint={t("traffic.trendChart.idleHint")}
                  emptyText={t("traffic.trendChart.empty")}
                  onSelectPoint={handleSelectDay}
                />
              ) : error ? (
                <div className="flex h-[204px] items-center justify-center rounded-md border border-line text-xs text-fg-muted">
                  {t("traffic.unavailableRetry")}
                </div>
              ) : (
                <div className="h-[204px] animate-pulse rounded-md bg-subtle/50" />
              )}
            </div>
          </div>

          {selectedDay && quartersError && quarters && (
            <p role="alert" className="mt-2 text-caption text-danger">
              {t("traffic.trend.refreshFailed", { error: quartersError })}
            </p>
          )}
        </section>

        <section aria-label={t("traffic.breakdown.title")} className="border-t border-line pt-5">
          <Toolbar className="mb-3">
            <div className="flex min-w-0 flex-wrap items-center gap-2">
              <SectionLabel>{t("traffic.breakdown.title")}</SectionLabel>
              <span className="text-caption text-fg-muted">
                {t("traffic.breakdown.samplingScope")}
              </span>
            </div>
            <SegmentedControl
              value={dimension}
              options={DIMENSION_OPTIONS.map((option) => ({
                id: option.id,
                label: t(option.labelKey),
              }))}
              onChange={setDimension}
              ariaLabel={t("traffic.breakdown.dimensionAria")}
            />
          </Toolbar>
          {stats ? (
            <TrafficBreakdown
              rows={
                dimension === "host"
                  ? stats.host
                  : dimension === "egress"
                    ? stats.egress
                    : dimension === "rule"
                      ? (stats.rule ?? [])
                      : (stats.process ?? [])
              }
              label={t(`traffic.dimension.${dimension}`)}
              rangeTotal={rangeTotal}
              emptyText={
                rangeTotal > 0
                  ? t("traffic.breakdown.emptyAttributed")
                  : t("traffic.breakdown.emptyNoData")
              }
            />
          ) : error ? (
            <div className="h-px" />
          ) : (
            <div className="h-40 animate-pulse rounded-md bg-subtle/50" />
          )}
          {!stats && !error && <span className="sr-only">{t("traffic.loading")}</span>}
          <p className="mt-2 text-caption leading-relaxed text-fg-muted">
            <Trans
              i18nKey="traffic.breakdown.note"
              components={{
                action: (
                  <TextButton
                    onClick={() => openSettingsSection("traffic-data")}
                    className="font-medium underline decoration-line-strong underline-offset-2"
                  />
                ),
              }}
            />
          </p>
        </section>
      </div>
    </PageContainer>
  );
}
