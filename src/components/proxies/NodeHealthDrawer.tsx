import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { ArrowLeft, RefreshCw, X } from "lucide-react";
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
  Select,
  Table,
  TableHeaderCell,
  TextButton,
  ToggleChip,
} from "@/components/ui";
import { cn } from "@/lib/cn";
import { formatDateTime, formatPercent, formatRelativeTime } from "@/lib/format";
import {
  MAX_COMPARED_NODES,
  MIN_RANKED_SAMPLES,
  buildNodeComparison,
  filterNodesByGroup,
  listAvailableHealthGroups,
  rankNodesForLeaderboard,
  type NodeHealthOverviewMode,
  type RankedNodeHealth,
} from "@/lib/nodeStability";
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
const ALL_GROUPS = "";
const TOP_COMPARE_COUNT = 3;
const TIMELINE_HEIGHT_CLASS = "h-16";
const MIN_BAR_PERCENT = 4;
const TIMELINE_MAX_COLUMNS = 120;
const NO_NODES: NodeHealthNode[] = [];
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

function NodeSwitchButton({
  nodeName,
  groupName,
  isCurrent,
  disabled,
  onSelect,
}: {
  nodeName: string;
  groupName: string;
  isCurrent: boolean;
  disabled: boolean;
  onSelect: (groupName: string, nodeName: string) => void;
}) {
  const { t } = useTranslation();
  if (isCurrent) {
    return (
      <Button
        size="xs"
        variant="secondary"
        disabled
        aria-label={t("proxies.nodeHealth.actions.currentNodeAria", { name: nodeName })}
      >
        {t("proxies.nodeHealth.actions.current")}
      </Button>
    );
  }
  const useLabel = t("proxies.nodeHealth.actions.useNodeInGroupAria", {
    name: nodeName,
    group: groupName,
  });
  return (
    <Button
      size="xs"
      variant="secondary"
      disabled={disabled}
      aria-label={useLabel}
      title={useLabel}
      onClick={() => onSelect(groupName, nodeName)}
    >
      {t("proxies.nodeHealth.actions.use")}
    </Button>
  );
}

function ComparisonMetricRow({
  label,
  entries,
  winner,
  getValue,
  render,
}: {
  label: string;
  entries: RankedNodeHealth[];
  winner: number | null;
  getValue: (entry: RankedNodeHealth) => number | null;
  render: (entry: RankedNodeHealth, isWinner: boolean) => ReactNode;
}) {
  return (
    <tr className="border-b border-line">
      <td className="py-2 pr-2 text-fg-muted">{label}</td>
      {entries.map((entry) => {
        const isWinner = winner !== null && getValue(entry) === winner;
        return (
          <td
            key={entry.node.node}
            data-winner={isWinner ? "true" : undefined}
            className="py-2 pr-2 last:pr-0"
          >
            {render(entry, isWinner)}
          </td>
        );
      })}
    </tr>
  );
}

interface NodeHealthDrawerProps {
  open: boolean;
  onClose: () => void;
  initialNode?: string | null;
  coreRunning?: boolean;
  switchableGroupForNode?: (nodeName: string, preferredGroup?: string | null) => string | null;
  activeNodeInGroup?: (groupName: string) => string | null;
  onSelectNode?: (groupName: string, nodeName: string) => Promise<void>;
}

export function NodeHealthDrawer({
  open,
  onClose,
  initialNode = null,
  coreRunning = false,
  switchableGroupForNode,
  activeNodeInGroup,
  onSelectNode,
}: NodeHealthDrawerProps) {
  const { t } = useTranslation();
  const [windowHours, setWindowHours] = useState<WindowHours>(24);
  const [selectedNode, setSelectedNode] = useState<string | null>(initialNode);
  const [overviewMode, setOverviewMode] = useState<NodeHealthOverviewMode>("issues");
  const [groupFilter, setGroupFilter] = useState<string>(ALL_GROUPS);
  const [comparedNodes, setComparedNodes] = useState<string[]>([]);
  const [switchingNode, setSwitchingNode] = useState<string | null>(null);
  const [report, setReport] = useState<NodeHealthReport | null>(null);
  const [series, setSeries] = useState<NodeHealthSeries | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const requestRef = useRef(0);
  const mountedRef = useRef(true);
  const prevOpenRef = useRef(false);
  const switchingRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    const justOpened = open && !prevOpenRef.current;
    prevOpenRef.current = open;
    if (!open) return;
    setSelectedNode(initialNode ?? null);
    if (justOpened) {
      setOverviewMode("issues");
    }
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

  const activeReport = useMemo(
    () => (report !== null && report.windowHours === windowHours ? report : null),
    [report, windowHours]
  );
  const activeSeries = useMemo(
    () =>
      series !== null &&
      selectedNode !== null &&
      series.node === selectedNode &&
      series.windowHours === windowHours
        ? series
        : null,
    [series, selectedNode, windowHours]
  );
  const nodes = useMemo(() => activeReport?.nodes ?? NO_NODES, [activeReport]);
  const availableGroups = useMemo(() => listAvailableHealthGroups(nodes), [nodes]);
  const effectiveGroupFilter =
    groupFilter !== ALL_GROUPS && availableGroups.includes(groupFilter) ? groupFilter : ALL_GROUPS;
  const preferredGroup = effectiveGroupFilter === ALL_GROUPS ? null : effectiveGroupFilter;

  useEffect(() => {
    if (groupFilter !== ALL_GROUPS && !availableGroups.includes(groupFilter)) {
      setGroupFilter(ALL_GROUPS);
    }
  }, [groupFilter, availableGroups]);

  const rankedAllNodes = useMemo(() => rankNodesForLeaderboard(nodes), [nodes]);
  const filteredNodes = useMemo(
    () => filterNodesByGroup(nodes, effectiveGroupFilter),
    [nodes, effectiveGroupFilter]
  );
  const rankedFilteredNodes = useMemo(
    () => rankNodesForLeaderboard(filteredNodes),
    [filteredNodes]
  );

  const comparison = useMemo(
    () => buildNodeComparison(comparedNodes, nodes),
    [comparedNodes, nodes]
  );
  const activeComparedNames = useMemo(
    () => comparison.entries.map((item) => item.node.node),
    [comparison.entries]
  );
  const activeComparedSet = useMemo(() => new Set(activeComparedNames), [activeComparedNames]);
  const activeComparedCount = activeComparedNames.length;

  const toggleCompareNode = useCallback(
    (nodeName: string) => {
      setComparedNodes((prev) => {
        const availableSet = new Set(nodes.map((node) => node.node));
        const active = prev.filter((name) => availableSet.has(name));
        if (active.includes(nodeName)) {
          return active.filter((name) => name !== nodeName);
        }
        if (active.length >= MAX_COMPARED_NODES) {
          return active;
        }
        return [...active, nodeName];
      });
    },
    [nodes]
  );

  const removeCompareNode = useCallback((nodeName: string) => {
    setComparedNodes((prev) => prev.filter((name) => name !== nodeName));
  }, []);

  const selectTopNodesForCompare = useCallback(() => {
    const topNames = rankedAllNodes
      .slice(0, Math.min(TOP_COMPARE_COUNT, MAX_COMPARED_NODES))
      .map((item) => item.node.node);
    setComparedNodes(topNames);
  }, [rankedAllNodes]);

  const clearComparedNodes = useCallback(() => {
    setComparedNodes([]);
  }, []);

  const resolveSwitchGroup = useCallback(
    (nodeName: string, preferredGroup: string | null = null): string | null => {
      if (!coreRunning || !onSelectNode || !switchableGroupForNode) return null;
      return switchableGroupForNode(nodeName, preferredGroup);
    },
    [coreRunning, onSelectNode, switchableGroupForNode]
  );

  const handleSelectNode = useCallback(
    async (groupName: string, nodeName: string) => {
      if (!coreRunning || !onSelectNode || switchingRef.current) return;
      switchingRef.current = true;
      setSwitchingNode(nodeName);
      try {
        await onSelectNode(groupName, nodeName);
      } catch {
        return;
      } finally {
        switchingRef.current = false;
        if (mountedRef.current) {
          setSwitchingNode(null);
        }
      }
    },
    [coreRunning, onSelectNode]
  );

  const entry = selectedNode ? nodes.find((node) => node.node === selectedNode) : undefined;
  const samples = activeSeries?.samples ?? NO_SAMPLES;
  const failures = activeSeries?.failures ?? [];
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

  const overviewOptions = useMemo(() => {
    const compareLabel =
      activeComparedCount > 0
        ? t("proxies.nodeHealth.modes.compareCount", { count: activeComparedCount })
        : t("proxies.nodeHealth.modes.compare");
    return [
      { id: "issues" as const, label: t("proxies.nodeHealth.modes.issues") },
      { id: "leaderboard" as const, label: t("proxies.nodeHealth.modes.leaderboard") },
      { id: "compare" as const, label: compareLabel },
    ];
  }, [t, activeComparedCount]);

  const sampleCount = samples.length;
  const timelineRate = timelineRateLabel(entry, samples);

  const selectedIsCompared = selectedNode !== null && activeComparedSet.has(selectedNode);
  const selectedCanCompare =
    selectedIsCompared || (entry !== undefined && activeComparedCount < MAX_COMPARED_NODES);
  const selectedSwitchGroup =
    selectedNode !== null ? resolveSwitchGroup(selectedNode, preferredGroup) : null;
  const selectedIsActive =
    selectedSwitchGroup !== null &&
    selectedNode !== null &&
    activeNodeInGroup?.(selectedSwitchGroup) === selectedNode;
  const selectedUseLabel =
    selectedNode !== null && selectedSwitchGroup !== null
      ? t("proxies.nodeHealth.actions.useNodeInGroupAria", {
          name: selectedNode,
          group: selectedSwitchGroup,
        })
      : undefined;

  const hasAnySwitchableCompared = comparison.entries.some(
    (item) => resolveSwitchGroup(item.node.node, null) !== null
  );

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

        <div className="flex flex-col items-start gap-2">
          <SegmentedControl
            value={String(windowHours)}
            options={windowOptions}
            ariaLabel={t("proxies.nodeHealth.windowAriaLabel")}
            onChange={(next) => setWindowHours(Number(next) as WindowHours)}
          />
          {selectedNode === null && (
            <SegmentedControl
              value={overviewMode}
              options={overviewOptions}
              ariaLabel={t("proxies.nodeHealth.modes.ariaLabel")}
              onChange={setOverviewMode}
            />
          )}
        </div>

        {selectedNode === null ? (
          <>
            {overviewMode === "issues" && (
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
            )}

            {overviewMode === "leaderboard" && (
              <DrawerSection
                title={t("proxies.nodeHealth.leaderboard.title")}
                badge={<Badge variant="neutral">{rankedFilteredNodes.length}</Badge>}
                description={t("proxies.nodeHealth.leaderboard.caption", {
                  minSamples: MIN_RANKED_SAMPLES,
                })}
              >
                {availableGroups.length > 1 && (
                  <div className="flex items-center gap-2">
                    <span className="text-caption text-fg-muted">
                      {t("proxies.nodeHealth.leaderboard.groupFilterLabel")}
                    </span>
                    <Select
                      size="sm"
                      value={effectiveGroupFilter}
                      aria-label={t("proxies.nodeHealth.leaderboard.groupFilterAria")}
                      className="w-44"
                      onChange={(event) => setGroupFilter(event.target.value)}
                    >
                      <option value={ALL_GROUPS}>
                        {t("proxies.nodeHealth.leaderboard.allGroups")}
                      </option>
                      {availableGroups.map((group) => (
                        <option key={group} value={group}>
                          {group === MANUAL_GROUP ? t("proxies.nodeHealth.group.manual") : group}
                        </option>
                      ))}
                    </Select>
                  </div>
                )}

                {rankedFilteredNodes.length > 0 && (
                  <ListGroup>
                    {rankedFilteredNodes.map((ranked) => {
                      const isCompared = activeComparedSet.has(ranked.node.node);
                      const compareDisabled =
                        !isCompared && activeComparedCount >= MAX_COMPARED_NODES;
                      const switchGroup = resolveSwitchGroup(ranked.node.node, preferredGroup);
                      const isCurrent =
                        switchGroup !== null &&
                        activeNodeInGroup?.(switchGroup) === ranked.node.node;

                      return (
                        <ListRow key={ranked.node.node} hoverable className="gap-3">
                          <div className="flex min-w-0 flex-1 items-start gap-2.5">
                            <Num className="mt-0.5 w-6 shrink-0 text-caption font-medium text-fg-muted">
                              #{ranked.rank}
                            </Num>
                            <div className="min-w-0 flex-1">
                              <div className="flex flex-wrap items-center gap-1.5">
                                <TextButton
                                  aria-label={t("proxies.nodeHealth.overview.openAria", {
                                    name: ranked.node.node,
                                  })}
                                  className="max-w-full truncate text-body font-medium text-fg"
                                  onClick={() => setSelectedNode(ranked.node.node)}
                                >
                                  <span className="truncate">{ranked.node.node}</span>
                                </TextButton>
                                {ranked.lowConfidence && (
                                  <Badge variant="neutral">
                                    {t("proxies.nodeHealth.leaderboard.lowConfidence")}
                                  </Badge>
                                )}
                                {ranked.node.consecutiveFailures > 0 && (
                                  <Badge variant="danger">
                                    {t("proxies.nodeHealth.failingBadge", {
                                      count: ranked.node.consecutiveFailures,
                                    })}
                                  </Badge>
                                )}
                              </div>
                              <div className="mt-0.5 flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-caption text-fg-muted">
                                <Num className="text-fg-secondary">
                                  {successRateLabel(ranked.node.successRate)}
                                </Num>
                                <LatencyValue
                                  delay={ranked.node.p95DelayMs}
                                  timeoutLabel={t("proxies.actions.timeout")}
                                  fallback="—"
                                  className="text-caption"
                                />
                                <Num>
                                  {ranked.node.jitterMs != null
                                    ? t("proxies.nodeHealth.detail.jitterValue", {
                                        value: ranked.node.jitterMs,
                                      })
                                    : "—"}
                                </Num>
                                <Num>
                                  {t("proxies.nodeHealth.groupSamples", {
                                    count: ranked.node.sampleCount,
                                  })}
                                </Num>
                              </div>
                            </div>
                          </div>

                          <div className="flex shrink-0 items-center gap-1.5">
                            <Badge
                              variant="neutral"
                              title={t("proxies.nodeHealth.leaderboard.scoreLabel")}
                              aria-label={t("proxies.nodeHealth.leaderboard.scoreAria", {
                                score: ranked.score,
                              })}
                            >
                              <Num>{ranked.score}</Num>
                            </Badge>
                            <ToggleChip
                              active={isCompared}
                              disabled={compareDisabled}
                              aria-label={t(
                                isCompared
                                  ? "proxies.nodeHealth.compare.removeAria"
                                  : "proxies.nodeHealth.compare.addAria",
                                { name: ranked.node.node }
                              )}
                              onClick={() => toggleCompareNode(ranked.node.node)}
                            >
                              {isCompared
                                ? t("proxies.nodeHealth.compare.selected")
                                : t("proxies.nodeHealth.compare.addShort")}
                            </ToggleChip>
                            {switchGroup !== null && (
                              <NodeSwitchButton
                                nodeName={ranked.node.node}
                                groupName={switchGroup}
                                isCurrent={isCurrent}
                                disabled={switchingNode !== null}
                                onSelect={(group, node) => void handleSelectNode(group, node)}
                              />
                            )}
                          </div>
                        </ListRow>
                      );
                    })}
                  </ListGroup>
                )}

                {rankedFilteredNodes.length === 0 && error === null && (
                  <EmptyState>{t("proxies.nodeHealth.empty")}</EmptyState>
                )}
              </DrawerSection>
            )}

            {overviewMode === "compare" && (
              <DrawerSection
                title={t("proxies.nodeHealth.compare.title")}
                badge={
                  <Badge variant="neutral" mono>
                    {activeComparedCount} / {MAX_COMPARED_NODES}
                  </Badge>
                }
              >
                {nodes.length < 2 ? (
                  error === null && (
                    <EmptyState>{t("proxies.nodeHealth.compare.needMoreNodes")}</EmptyState>
                  )
                ) : (
                  <div className="space-y-4">
                    <div className="space-y-2">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-caption text-fg-muted">
                          {t("proxies.nodeHealth.compare.pickerTitle")}
                        </span>
                        <Button
                          size="xs"
                          variant="secondary"
                          disabled={nodes.length < 2}
                          onClick={selectTopNodesForCompare}
                        >
                          {t("proxies.nodeHealth.compare.pickTop3")}
                        </Button>
                        {activeComparedCount > 0 && (
                          <Button size="xs" variant="ghost" onClick={clearComparedNodes}>
                            {t("proxies.nodeHealth.compare.clear")}
                          </Button>
                        )}
                      </div>
                      <div className="flex max-h-36 flex-wrap gap-1.5 overflow-y-auto">
                        {rankedAllNodes.map((ranked) => {
                          const selected = activeComparedSet.has(ranked.node.node);
                          const disabled = !selected && activeComparedCount >= MAX_COMPARED_NODES;
                          return (
                            <ToggleChip
                              key={ranked.node.node}
                              active={selected}
                              disabled={disabled}
                              onClick={() => toggleCompareNode(ranked.node.node)}
                            >
                              {ranked.node.node}
                            </ToggleChip>
                          );
                        })}
                      </div>
                    </div>

                    {comparison.entries.length < 2 ? (
                      <EmptyState
                        action={
                          <Button size="xs" variant="secondary" onClick={selectTopNodesForCompare}>
                            {t("proxies.nodeHealth.compare.pickTop3")}
                          </Button>
                        }
                      >
                        {t("proxies.nodeHealth.compare.pickHint")}
                      </EmptyState>
                    ) : (
                      <Table>
                        <colgroup>
                          <col className="w-24" />
                          {comparison.entries.map((item) => (
                            <col key={item.node.node} />
                          ))}
                        </colgroup>
                        <thead>
                          <tr className="border-b border-line text-left text-fg-muted">
                            <TableHeaderCell>
                              {t("proxies.nodeHealth.compare.metric")}
                            </TableHeaderCell>
                            {comparison.entries.map((item) => (
                              <TableHeaderCell key={item.node.node}>
                                <div className="flex items-center justify-between gap-1">
                                  <TextButton
                                    aria-label={t("proxies.nodeHealth.overview.openAria", {
                                      name: item.node.node,
                                    })}
                                    className="min-w-0 truncate text-caption font-medium text-fg"
                                    onClick={() => setSelectedNode(item.node.node)}
                                  >
                                    <span className="truncate">{item.node.node}</span>
                                  </TextButton>
                                  <Button
                                    size="icon-xs"
                                    variant="ghost"
                                    aria-label={t("proxies.nodeHealth.compare.removeAria", {
                                      name: item.node.node,
                                    })}
                                    onClick={() => removeCompareNode(item.node.node)}
                                  >
                                    <Icon icon={X} size="xs" />
                                  </Button>
                                </div>
                              </TableHeaderCell>
                            ))}
                          </tr>
                        </thead>
                        <tbody>
                          <tr className="border-b border-line">
                            <td className="py-2 pr-2 text-fg-muted">
                              {t("proxies.nodeHealth.compare.rows.rank")}
                            </td>
                            {comparison.entries.map((item) => (
                              <td key={item.node.node} className="py-2 pr-2 last:pr-0">
                                <Num className="text-fg-secondary">#{item.rank}</Num>
                              </td>
                            ))}
                          </tr>

                          <ComparisonMetricRow
                            label={t("proxies.nodeHealth.compare.rows.score")}
                            entries={comparison.entries}
                            winner={comparison.winners.score}
                            getValue={(entry) => entry.score}
                            render={(entry, isWinner) => (
                              <Num
                                className={cn(isWinner ? "font-semibold text-accent" : "text-fg")}
                              >
                                {t("proxies.nodeHealth.compare.scoreValue", {
                                  score: entry.score,
                                })}
                              </Num>
                            )}
                          />

                          <ComparisonMetricRow
                            label={t("proxies.nodeHealth.compare.rows.successRate")}
                            entries={comparison.entries}
                            winner={comparison.winners.successRate}
                            getValue={(entry) => entry.node.successRate}
                            render={(entry, isWinner) => (
                              <Num
                                className={cn(isWinner ? "font-semibold text-accent" : "text-fg")}
                              >
                                {successRateLabel(entry.node.successRate)}
                              </Num>
                            )}
                          />

                          <ComparisonMetricRow
                            label={t("proxies.nodeHealth.compare.rows.p95")}
                            entries={comparison.entries}
                            winner={comparison.winners.p95DelayMs}
                            getValue={(entry) => entry.node.p95DelayMs}
                            render={(entry, isWinner) => (
                              <LatencyValue
                                delay={entry.node.p95DelayMs}
                                timeoutLabel={t("proxies.actions.timeout")}
                                fallback="—"
                                className={cn(
                                  "text-caption",
                                  isWinner && "font-semibold text-accent"
                                )}
                              />
                            )}
                          />

                          <ComparisonMetricRow
                            label={t("proxies.nodeHealth.compare.rows.jitter")}
                            entries={comparison.entries}
                            winner={comparison.winners.jitterMs}
                            getValue={(entry) => entry.node.jitterMs}
                            render={(entry, isWinner) => (
                              <Num
                                className={cn(
                                  isWinner ? "font-semibold text-accent" : "text-fg-secondary"
                                )}
                              >
                                {entry.node.jitterMs != null
                                  ? t("proxies.nodeHealth.detail.jitterValue", {
                                      value: entry.node.jitterMs,
                                    })
                                  : "—"}
                              </Num>
                            )}
                          />

                          <ComparisonMetricRow
                            label={t("proxies.nodeHealth.compare.rows.consecutiveFailures")}
                            entries={comparison.entries}
                            winner={comparison.winners.consecutiveFailures}
                            getValue={(entry) => entry.node.consecutiveFailures}
                            render={(entry, isWinner) => (
                              <Num
                                className={cn(
                                  isWinner ? "font-semibold text-accent" : "text-fg-secondary"
                                )}
                              >
                                {entry.node.consecutiveFailures}
                              </Num>
                            )}
                          />

                          <tr className="border-b border-line">
                            <td className="py-2 pr-2 text-fg-muted">
                              {t("proxies.nodeHealth.compare.rows.sampleCount")}
                            </td>
                            {comparison.entries.map((item) => (
                              <td key={item.node.node} className="py-2 pr-2 last:pr-0">
                                <div className="flex flex-wrap items-center gap-1">
                                  <Num className="text-fg-secondary">{item.node.sampleCount}</Num>
                                  {item.lowConfidence && (
                                    <Badge variant="neutral">
                                      {t("proxies.nodeHealth.leaderboard.lowConfidence")}
                                    </Badge>
                                  )}
                                </div>
                              </td>
                            ))}
                          </tr>

                          <tr className={cn(hasAnySwitchableCompared && "border-b border-line")}>
                            <td className="py-2 pr-2 text-fg-muted">
                              {t("proxies.nodeHealth.compare.rows.lastSuccess")}
                            </td>
                            {comparison.entries.map((item) => (
                              <td
                                key={item.node.node}
                                className="py-2 pr-2 text-fg-secondary last:pr-0"
                              >
                                {item.node.lastOkAt != null
                                  ? formatRelativeTime(item.node.lastOkAt)
                                  : "—"}
                              </td>
                            ))}
                          </tr>

                          {hasAnySwitchableCompared && (
                            <tr>
                              <td className="py-2 pr-2 text-fg-muted">
                                {t("proxies.nodeHealth.compare.rows.action")}
                              </td>
                              {comparison.entries.map((item) => {
                                const switchGroup = resolveSwitchGroup(item.node.node, null);
                                if (switchGroup === null) {
                                  return (
                                    <td
                                      key={item.node.node}
                                      className="py-2 pr-2 text-fg-muted last:pr-0"
                                    >
                                      —
                                    </td>
                                  );
                                }
                                const isCurrent =
                                  activeNodeInGroup?.(switchGroup) === item.node.node;
                                return (
                                  <td key={item.node.node} className="py-2 pr-2 last:pr-0">
                                    <NodeSwitchButton
                                      nodeName={item.node.node}
                                      groupName={switchGroup}
                                      isCurrent={isCurrent}
                                      disabled={switchingNode !== null}
                                      onSelect={(group, node) => void handleSelectNode(group, node)}
                                    />
                                  </td>
                                );
                              })}
                            </tr>
                          )}
                        </tbody>
                      </Table>
                    )}
                  </div>
                )}
              </DrawerSection>
            )}
          </>
        ) : (
          <>
            <DrawerSection>
              <div className="space-y-3">
                <div className="flex flex-wrap items-center gap-2">
                  <Button
                    size="xs"
                    variant="secondary"
                    disabled={!selectedCanCompare}
                    onClick={() => toggleCompareNode(selectedNode)}
                  >
                    {selectedIsCompared
                      ? t("proxies.nodeHealth.detail.removeFromCompare")
                      : t("proxies.nodeHealth.detail.addToCompare")}
                  </Button>
                  {selectedSwitchGroup !== null &&
                    (selectedIsActive ? (
                      <Button size="xs" variant="secondary" disabled>
                        {t("proxies.nodeHealth.detail.currentNode")}
                      </Button>
                    ) : (
                      <Button
                        size="xs"
                        variant="primary"
                        disabled={switchingNode !== null}
                        aria-label={selectedUseLabel}
                        title={selectedUseLabel}
                        onClick={() => void handleSelectNode(selectedSwitchGroup, selectedNode)}
                      >
                        {t("proxies.nodeHealth.detail.useNode")}
                      </Button>
                    ))}
                </div>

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
                  {activeSeries && activeSeries.total > samples.length && (
                    <p className="text-caption text-fg-muted">
                      {t("proxies.nodeHealth.detail.downsampled", {
                        shown: samples.length,
                        total: activeSeries.total,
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
