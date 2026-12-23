import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { ArrowLeft, RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  DrawerSection,
  DrawerSections,
  EmptyState,
  Icon,
  InlineAlert,
  LatencyValue,
  ListGroup,
  ListRow,
  Num,
  RightDrawer,
  SegmentedControl,
} from "@/components/ui";
import { cn } from "@/lib/cn";
import { formatDateTime, formatPercent, formatRelativeTime } from "@/lib/format";
import { getNodeHealthReport, getNodeHealthSamples } from "@/services/tauri";
import type {
  NodeHealthNode,
  NodeHealthReport,
  NodeHealthSample,
  NodeHealthSeries,
} from "@/types/vanta";

const WINDOW_HOURS = [1, 24, 168] as const;
type WindowHours = (typeof WINDOW_HOURS)[number];

const WINDOW_LABEL_KEY = {
  1: "proxies.nodeHealth.window.hour",
  24: "proxies.nodeHealth.window.day",
  168: "proxies.nodeHealth.window.week",
} as const;

const MANUAL_GROUP = "manual";
const TIMELINE_HEIGHT_CLASS = "h-16";
const MIN_BAR_PERCENT = 4;
const TIMELINE_MAX_COLUMNS = 120;
const NO_SAMPLES: NodeHealthSample[] = [];

interface TimelineBar {
  key: string;
  failed: boolean;
  delayMs: number;
}

function toTimelineBars(samples: NodeHealthSample[]): TimelineBar[] {
  if (samples.length <= TIMELINE_MAX_COLUMNS) {
    return samples.map((sample, index) => ({
      key: `${sample.ts}-${sample.group}-${index}`,
      failed: !sample.ok,
      delayMs: sample.delayMs ?? 0,
    }));
  }
  const bucketSize = Math.ceil(samples.length / TIMELINE_MAX_COLUMNS);
  const bars: TimelineBar[] = [];
  for (let start = 0; start < samples.length; start += bucketSize) {
    const bucket = samples.slice(start, start + bucketSize);
    bars.push({
      key: `bucket-${start}`,
      failed: bucket.some((sample) => !sample.ok),
      delayMs: bucket.reduce((max, sample) => Math.max(max, sample.delayMs ?? 0), 0),
    });
  }
  return bars;
}

function barHeightPercent(bar: TimelineBar, maxDelayMs: number): string {
  if (bar.failed) return "100%";
  if (maxDelayMs <= 0) return `${MIN_BAR_PERCENT}%`;
  return `${Math.max(MIN_BAR_PERCENT, (bar.delayMs / maxDelayMs) * 100)}%`;
}

function successRateLabel(rate: number): string {
  return formatPercent(rate * 100, 0);
}

function timelineRateLabel(entry: NodeHealthNode | undefined, samples: NodeHealthSample[]): string {
  if (entry) return successRateLabel(entry.successRate);
  if (samples.length === 0) return "—";
  const okCount = samples.filter((sample) => sample.ok).length;
  return successRateLabel(okCount / samples.length);
}

function MetricTile({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div>
      <div className="text-caption text-fg-muted">{label}</div>
      {children}
    </div>
  );
}

export function NodeHealthDrawer({
  open,
  onClose,
  initialNode = null,
}: {
  open: boolean;
  onClose: () => void;
  initialNode?: string | null;
}) {
  const { t } = useTranslation();
  const [windowHours, setWindowHours] = useState<WindowHours>(24);
  const [selectedNode, setSelectedNode] = useState<string | null>(initialNode);
  const [report, setReport] = useState<NodeHealthReport | null>(null);
  const [series, setSeries] = useState<NodeHealthSeries | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const requestRef = useRef(0);

  useEffect(() => {
    if (!open) return;
    setSelectedNode(initialNode ?? null);
  }, [open, initialNode]);

  const load = useCallback(async () => {
    const requestId = ++requestRef.current;
    const isCurrent = () => requestId === requestRef.current;
    setLoading(true);
    try {
      const nextReport = await getNodeHealthReport(windowHours);
      if (!isCurrent()) return;
      setReport(nextReport);
      setError(null);
      const nextSeries = selectedNode
        ? await getNodeHealthSamples(selectedNode, windowHours)
        : null;
      if (!isCurrent()) return;
      setSeries(nextSeries);
    } catch (err) {
      if (!isCurrent()) return;
      setError(String(err));
    } finally {
      if (isCurrent()) setLoading(false);
    }
  }, [selectedNode, windowHours]);

  useEffect(() => {
    if (!open) return;
    void load();
  }, [open, load]);

  const nodes = report?.nodes ?? [];
  const entry: NodeHealthNode | undefined = selectedNode
    ? nodes.find((node) => node.node === selectedNode)
    : undefined;
  const samples = series?.samples ?? NO_SAMPLES;
  const failures = series?.failures ?? [];
  const groups = entry?.groups ?? [];
  const maxDelayMs = useMemo(
    () => samples.reduce((max, sample) => Math.max(max, sample.delayMs ?? 0), 0),
    [samples]
  );
  const timelineBars = useMemo(() => toTimelineBars(samples), [samples]);

  const windowOptions = useMemo(
    () =>
      WINDOW_HOURS.map((hours) => ({
        id: String(hours),
        label: t(WINDOW_LABEL_KEY[hours]),
      })),
    [t]
  );

  const sampleCount = samples.length;
  const timelineRate = timelineRateLabel(entry, samples);

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={selectedNode ?? t("proxies.nodeHealth.title")}
      subtitle={selectedNode ? undefined : t("proxies.nodeHealth.subtitle")}
      ariaLabel={t("proxies.nodeHealth.title")}
      closeLabel={t("proxies.nodeHealth.closeLabel")}
      leading={
        selectedNode ? (
          <Button
            size="icon-xs"
            variant="ghost"
            aria-label={t("proxies.nodeHealth.detail.back")}
            onClick={() => setSelectedNode(null)}
          >
            <Icon icon={ArrowLeft} />
          </Button>
        ) : undefined
      }
      trailing={
        <Button
          size="icon-xs"
          variant="ghost"
          aria-label={t("proxies.nodeHealth.refresh")}
          title={t("proxies.nodeHealth.refresh")}
          disabled={loading}
          onClick={() => void load()}
        >
          <Icon icon={RefreshCw} />
        </Button>
      }
    >
      <DrawerSections>
        {error !== null && (
          <InlineAlert variant="error">
            {t("proxies.nodeHealth.loadFailed", { message: error })}
          </InlineAlert>
        )}

        <SegmentedControl
          value={String(windowHours)}
          options={windowOptions}
          ariaLabel={t("proxies.nodeHealth.windowAriaLabel")}
          onChange={(next) => setWindowHours(Number(next) as WindowHours)}
        />

        {selectedNode === null ? (
          <DrawerSection
            title={t("proxies.nodeHealth.overview.title")}
            badge={<Badge variant="neutral">{nodes.length}</Badge>}
          >
            {nodes.length > 0 && (
              <ListGroup>
                {nodes.map((node) => (
                  <ListRow
                    key={node.node}
                    as="button"
                    interactive
                    aria-label={t("proxies.nodeHealth.overview.openAria", { name: node.node })}
                    onClick={() => setSelectedNode(node.node)}
                  >
                    <div className="min-w-0">
                      <div className="truncate text-body text-fg">{node.node}</div>
                      <div className="mt-0.5 truncate text-caption text-fg-muted">
                        {t("proxies.nodeHealth.overview.caption", {
                          samples: node.sampleCount,
                          groups: node.groups.length,
                        })}
                      </div>
                    </div>
                    <div className="flex shrink-0 items-center gap-2">
                      {node.consecutiveFailures > 0 && (
                        <Badge variant="danger">
                          {t("proxies.nodeHealth.failingBadge", {
                            count: node.consecutiveFailures,
                          })}
                        </Badge>
                      )}
                      <LatencyValue
                        delay={node.p95DelayMs}
                        timeoutLabel={t("proxies.actions.timeout")}
                        fallback="—"
                        className="text-caption"
                      />
                      <Num className="text-caption text-fg-secondary">
                        {successRateLabel(node.successRate)}
                      </Num>
                    </div>
                  </ListRow>
                ))}
              </ListGroup>
            )}
            {nodes.length === 0 && error === null && (
              <EmptyState>{t("proxies.nodeHealth.empty")}</EmptyState>
            )}
          </DrawerSection>
        ) : (
          <>
            <DrawerSection>
              <div className="space-y-3">
                <MetricTile label={t("proxies.nodeHealth.detail.successRate")}>
                  <Num as="div" className="text-display-sm leading-tight text-fg">
                    {entry ? successRateLabel(entry.successRate) : "—"}
                  </Num>
                </MetricTile>
                <div className="grid grid-cols-2 gap-x-4 gap-y-2 sm:grid-cols-3">
                  <MetricTile label={t("proxies.nodeHealth.detail.p95")}>
                    <LatencyValue
                      delay={entry?.p95DelayMs ?? null}
                      timeoutLabel={t("proxies.actions.timeout")}
                      fallback="—"
                      className="text-caption"
                    />
                  </MetricTile>
                  <MetricTile label={t("proxies.nodeHealth.detail.jitter")}>
                    <Num className="text-caption text-fg-secondary">
                      {entry?.jitterMs != null
                        ? t("proxies.nodeHealth.detail.jitterValue", { value: entry.jitterMs })
                        : "—"}
                    </Num>
                  </MetricTile>
                  <MetricTile label={t("proxies.nodeHealth.detail.consecutiveFailures")}>
                    <Num className="text-caption text-fg-secondary">
                      {entry ? entry.consecutiveFailures : "—"}
                    </Num>
                  </MetricTile>
                  <MetricTile label={t("proxies.nodeHealth.detail.lastSuccess")}>
                    <span className="text-caption text-fg-secondary">
                      {entry?.lastOkAt != null ? formatRelativeTime(entry.lastOkAt) : "—"}
                    </span>
                  </MetricTile>
                  <MetricTile label={t("proxies.nodeHealth.detail.sampleCount")}>
                    <Num className="text-caption text-fg-secondary">
                      {entry ? entry.sampleCount : "—"}
                    </Num>
                  </MetricTile>
                </div>
              </div>
            </DrawerSection>

            <DrawerSection title={t("proxies.nodeHealth.detail.timeline")}>
              {sampleCount > 0 && (
                <>
                  <div
                    role="img"
                    aria-label={t("proxies.nodeHealth.detail.timelineAria", {
                      count: sampleCount,
                      rate: timelineRate,
                    })}
                    className={cn("flex w-full items-end gap-px", TIMELINE_HEIGHT_CLASS)}
                  >
                    {timelineBars.map((bar) => (
                      <span
                        key={bar.key}
                        className={cn(
                          "min-w-px flex-1",
                          bar.failed ? "bg-danger" : "bg-fg-muted/40"
                        )}
                        style={{ height: barHeightPercent(bar, maxDelayMs) }}
                      />
                    ))}
                  </div>
                  {series && series.total > samples.length && (
                    <p className="text-caption text-fg-muted">
                      {t("proxies.nodeHealth.detail.downsampled", {
                        shown: samples.length,
                        total: series.total,
                      })}
                    </p>
                  )}
                </>
              )}
              {sampleCount === 0 && error === null && (
                <p className="text-caption text-fg-muted">
                  {t("proxies.nodeHealth.detail.noSamples")}
                </p>
              )}
            </DrawerSection>

            <DrawerSection
              title={t("proxies.nodeHealth.detail.failures")}
              badge={<Badge variant="neutral">{failures.length}</Badge>}
            >
              {failures.length === 0 && error === null && (
                <p className="text-caption text-fg-muted">
                  {t("proxies.nodeHealth.detail.noFailures")}
                </p>
              )}
              {failures.length > 0 && (
                <ListGroup>
                  {failures.map((failure, index) => (
                    <ListRow
                      key={`${failure.ts}-${failure.group}-${index}`}
                      className="min-h-0 gap-3 py-2"
                    >
                      <div className="min-w-0">
                        <Num className="text-caption text-fg-secondary">
                          {formatDateTime(failure.ts)}
                        </Num>
                        <div className="text-caption text-fg-muted">
                          {formatRelativeTime(failure.ts)}
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-2">
                        <Badge variant="neutral">
                          {t(`proxies.nodeHealth.source.${failure.source}`)}
                        </Badge>
                        {failure.group !== MANUAL_GROUP && (
                          <span className="truncate text-caption text-fg-muted">
                            {failure.group}
                          </span>
                        )}
                      </div>
                    </ListRow>
                  ))}
                </ListGroup>
              )}
            </DrawerSection>

            <DrawerSection title={t("proxies.nodeHealth.detail.groups")}>
              {groups.length === 0 && error === null && (
                <p className="text-caption text-fg-muted">
                  {t("proxies.nodeHealth.detail.noGroups")}
                </p>
              )}
              {groups.length > 0 && (
                <ListGroup>
                  {groups.map((share) => (
                    <ListRow key={share.group} className="min-h-0 gap-3 py-2">
                      <span className="min-w-0 flex-1 truncate text-xs text-fg">
                        {share.group === MANUAL_GROUP
                          ? t("proxies.nodeHealth.group.manual")
                          : share.group}
                      </span>
                      <Num className="shrink-0 text-caption text-fg-muted">
                        {t("proxies.nodeHealth.groupSamples", { count: share.sampleCount })}
                      </Num>
                      <Num className="shrink-0 text-caption text-fg-secondary">
                        {successRateLabel(share.successRate)}
                      </Num>
                    </ListRow>
                  ))}
                </ListGroup>
              )}
            </DrawerSection>
          </>
        )}
      </DrawerSections>
    </RightDrawer>
  );
}
