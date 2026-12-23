import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowDownUp, EyeOff, RefreshCw, Activity } from "lucide-react";
import { useTranslation } from "react-i18next";
import { DiagnosticsDrawer } from "@/components/proxies/DiagnosticsDrawer";
import { NodeHealthDrawer } from "@/components/proxies/NodeHealthDrawer";
import {
  GroupCard,
  isAutoGroupType,
  isPinFailed,
  type FilteredProxyGroup,
} from "@/components/proxies/GroupCard";
import { RouteSummary } from "@/components/proxies/RouteSummary";
import {
  Badge,
  Button,
  EmptyState,
  Icon,
  ListGroup,
  ListRow,
  Num,
  PageContainer,
  PageHeader,
  SearchInput,
  SectionLabel,
  SegmentedControl,
  Toolbar,
  ToolbarGroup,
} from "@/components/ui";
import {
  buildProxyGroupGraph,
  resolveDefaultEntryGroup,
  resolveEffectiveRoute,
} from "@/lib/proxyGroupGraph";
import { resolveSwitchableGroupForNode } from "@/lib/nodeStability";
import { formatBytes, formatExpireDate, formatRelativeTime } from "@/lib/format";
import { PROXY_MODE_OPTIONS } from "@/lib/proxyModes";
import { getNodeHealthReport } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { ProxyGroup } from "@/types/vanta";

type SortMode = "default" | "delay" | "name";

const UNTESTED_DELAY_RANK = 99999;

const HEALTH_REPORT_WINDOW_HOURS = 24;
const HEALTH_REPORT_INTERVAL_MS = 5 * 60 * 1000;

const NEXT_SORT_MODE: Record<SortMode, SortMode> = {
  default: "delay",
  delay: "name",
  name: "default",
};

const SORT_LABEL_KEY = {
  default: "proxies.sort.default",
  delay: "proxies.sort.delay",
  name: "proxies.sort.name",
} as const;

interface VisibleGroupItem {
  card: FilteredProxyGroup;
  matchedMember: boolean;
}

interface FilteredGroupMatch {
  card: FilteredProxyGroup;
  matchesQuery: boolean;
  matchedMember: boolean;
}

function collectVisibleGroups(
  names: string[],
  groupsByName: ReadonlyMap<string, ProxyGroup>,
  filterGroup: (group: ProxyGroup) => FilteredGroupMatch
): VisibleGroupItem[] {
  const items: VisibleGroupItem[] = [];
  for (const name of names) {
    const group = groupsByName.get(name);
    if (!group) continue;
    const result = filterGroup(group);
    if (result.matchesQuery) {
      items.push({ card: result.card, matchedMember: result.matchedMember });
    }
  }
  return items;
}

function delayRank(delay: number | null | undefined): number {
  return delay && delay > 0 ? delay : UNTESTED_DELAY_RANK;
}

export function ProxiesPage() {
  const { t } = useTranslation();
  const groups = useAppStore((s) => s.groups);
  const globalGroup = useAppStore((s) => s.globalGroup);
  const nodes = useAppStore((s) => s.nodes);
  const proxyProviders = useAppStore((s) => s.proxyProviders);
  const updateProxyProvider = useAppStore((s) => s.updateProxyProvider);
  const healthcheckProxyProvider = useAppStore((s) => s.healthcheckProxyProvider);
  const rules = useAppStore((s) => s.rules);
  const mode = useAppStore((s) => s.mode);
  const setMode = useAppStore((s) => s.setMode);
  const autoTestOnEnter = useAppStore((s) => s.autoTestOnEnter);
  const runAutoDelayTest = useAppStore((s) => s.runAutoDelayTest);
  const selectProxy = useAppStore((s) => s.selectProxy);
  const testGroupDelay = useAppStore((s) => s.testGroupDelay);
  const coreRunning = useAppStore((s) => s.coreRunning);
  const policySaved = useAppStore((s) => s.policySaved);
  const policyWorkspace = useAppStore((s) => s.policyWorkspace);
  const loadPolicyWorkspace = useAppStore((s) => s.loadPolicyWorkspace);
  const composition = useAppStore((s) => s.composition);
  const profiles = useAppStore((s) => s.profiles);
  const compositionDiagnostics = useAppStore((s) => s.compositionDiagnostics);
  const openPolicy = useAppStore((s) => s.openPolicy);
  const customGroupCount = policySaved.policies.filter((p) => p.enabled).length;
  const claimedGroupNames = useMemo(
    () => new Set(Object.keys(policyWorkspace?.claimedGroups ?? {})),
    [policyWorkspace?.claimedGroups]
  );

  const profileFingerprint = useMemo(
    () => profiles.map((p) => `${p.id}:${p.updatedAt}`).join("|"),
    [profiles]
  );

  useEffect(() => {
    void loadPolicyWorkspace();
  }, [loadPolicyWorkspace, composition, profileFingerprint]);

  // Composer-generated groups stay in the runtime config (profile rules and
  // per-source switching need them) but are presented as source buckets instead
  // of standalone policy-group cards.
  const hiddenGroupNames = useMemo(
    () =>
      new Set(
        (compositionDiagnostics?.syntheticGroups ?? [])
          .filter((group) => group.kind === "dedicated")
          .map((group) => group.name)
      ),
    [compositionDiagnostics]
  );
  const labelByGroupName = useMemo(() => {
    const map = new Map<string, string>();
    for (const item of compositionDiagnostics?.renames ?? []) {
      if (item.kind === "group") {
        map.set(item.renamed, `${item.sourceLabel} · ${item.original}`);
      }
    }
    for (const group of compositionDiagnostics?.syntheticGroups ?? []) {
      if (group.kind === "dedicated" && group.label) {
        map.set(group.name, group.label);
      }
    }
    return map;
  }, [compositionDiagnostics]);

  const labelFor = useCallback(
    (name: string) => labelByGroupName.get(name) ?? name,
    [labelByGroupName]
  );

  const [query, setQuery] = useState("");
  const [sortMode, setSortMode] = useState<SortMode>("default");
  const [hideTimeout, setHideTimeout] = useState(false);
  const [diagnosticsOpen, setDiagnosticsOpen] = useState(false);
  const [healthOpen, setHealthOpen] = useState(false);
  const [healthNode, setHealthNode] = useState<string | null>(null);
  const [healthNodeNames, setHealthNodeNames] = useState<ReadonlySet<string>>(() => new Set());
  const [unhealthyNodeCount, setUnhealthyNodeCount] = useState(0);
  const [healthReportTick, setHealthReportTick] = useState(0);
  const healthOpenRef = useRef(false);
  const targetDiagnosticsOpen = useAppStore((s) => s.targetDiagnostics.open);
  const openTargetDiagnostics = useAppStore((s) => s.openTargetDiagnostics);
  const closeTargetDiagnostics = useAppStore((s) => s.closeTargetDiagnostics);
  const [busyProviders, setBusyProviders] = useState<Set<string>>(() => new Set());
  const setProviderBusy = (name: string, busy: boolean) =>
    setBusyProviders((prev) => {
      const next = new Set(prev);
      if (busy) next.add(name);
      else next.delete(name);
      return next;
    });
  const runProviderAction = (name: string, action: (name: string) => Promise<void>) => {
    setProviderBusy(name, true);
    void action(name).finally(() => setProviderBusy(name, false));
  };
  const [expandedOverrides, setExpandedOverrides] = useState<Record<string, boolean>>({});
  const [highlightedGroup, setHighlightedGroup] = useState<string | null>(null);

  const cardRefs = useRef<Map<string, HTMLElement>>(new Map());
  const highlightTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    if (!autoTestOnEnter || !coreRunning) return;
    void runAutoDelayTest("enter");
  }, [autoTestOnEnter, coreRunning, runAutoDelayTest]);

  useEffect(() => {
    let cancelled = false;
    const loadHealthReport = async () => {
      const report = await getNodeHealthReport(HEALTH_REPORT_WINDOW_HOURS).catch(() => null);
      if (cancelled || !report) return;
      setHealthNodeNames(new Set(report.nodes.map((node) => node.node)));
      setUnhealthyNodeCount(report.nodes.filter((node) => node.consecutiveFailures > 0).length);
    };
    void loadHealthReport();
    const timer = window.setInterval(() => void loadHealthReport(), HEALTH_REPORT_INTERVAL_MS);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [coreRunning, healthReportTick]);

  useEffect(() => {
    if (healthOpenRef.current && !healthOpen) setHealthReportTick((tick) => tick + 1);
    healthOpenRef.current = healthOpen;
  }, [healthOpen]);

  useEffect(() => {
    if (targetDiagnosticsOpen) {
      setDiagnosticsOpen(false);
      setHealthOpen(false);
    }
  }, [targetDiagnosticsOpen]);

  const handleOpenTargetDiagnostics = useCallback(() => {
    setDiagnosticsOpen(false);
    setHealthOpen(false);
    openTargetDiagnostics();
  }, [openTargetDiagnostics]);

  const openDiagnostics = useCallback(() => {
    closeTargetDiagnostics();
    setHealthOpen(false);
    setDiagnosticsOpen(true);
  }, [closeTargetDiagnostics]);

  const openNodeHealth = useCallback(
    (node: string | null) => {
      closeTargetDiagnostics();
      setDiagnosticsOpen(false);
      setHealthNode(node);
      setHealthOpen(true);
    },
    [closeTargetDiagnostics]
  );

  useEffect(() => {
    return () => {
      if (highlightTimerRef.current) clearTimeout(highlightTimerRef.current);
    };
  }, []);

  function cycleSort(): void {
    setSortMode((prev) => NEXT_SORT_MODE[prev]);
  }

  const sortLabel = t(SORT_LABEL_KEY[sortMode]);

  const graph = useMemo(() => buildProxyGroupGraph(groups, rules, mode), [groups, rules, mode]);
  const groupsByName = useMemo(() => new Map(groups.map((group) => [group.name, group])), [groups]);
  const defaultEntryName = useMemo(
    () => resolveDefaultEntryGroup(groups, rules, mode),
    [groups, rules, mode]
  );

  const switchableGroups = useMemo(() => {
    if (mode === "direct") return [];
    if (mode === "global") {
      return globalGroup ? [{ ...globalGroup, name: "GLOBAL" }] : [];
    }
    if (compositionDiagnostics === null) return [];
    const orphanNameSet = new Set(graph.orphanNames);
    return groups.filter(
      (group) => !hiddenGroupNames.has(group.name) && !orphanNameSet.has(group.name)
    );
  }, [mode, globalGroup, compositionDiagnostics, groups, hiddenGroupNames, graph.orphanNames]);

  const switchableGroupForNode = useCallback(
    (nodeName: string, preferredGroup?: string | null) => {
      if (preferredGroup) {
        const direct = resolveSwitchableGroupForNode(nodeName, switchableGroups, preferredGroup);
        if (direct === preferredGroup) return direct;
      }
      return resolveSwitchableGroupForNode(nodeName, switchableGroups, defaultEntryName);
    },
    [switchableGroups, defaultEntryName]
  );

  const activeNodeInGroup = useCallback(
    (groupName: string) => {
      if (groupName === "GLOBAL" && globalGroup) return globalGroup.now;
      return groupsByName.get(groupName)?.now ?? null;
    },
    [globalGroup, groupsByName]
  );

  const defaultRoute = useMemo(() => {
    if (!defaultEntryName) return null;
    return resolveEffectiveRoute(defaultEntryName, groupsByName);
  }, [defaultEntryName, groupsByName]);

  const normalizedQuery = query.trim().toLowerCase();

  // Order groups for Layer 2:
  // - rule: default entry -> other rule entries -> referenced subgroups
  // - global: GLOBAL only
  // - direct: none
  const { entryGroupNames, subgroupNames } = useMemo(() => {
    if (mode === "direct")
      return { entryGroupNames: [] as string[], subgroupNames: [] as string[] };
    if (mode === "global") {
      return {
        entryGroupNames: defaultEntryName ? [defaultEntryName] : [],
        subgroupNames: [] as string[],
      };
    }

    const orderedEntries: string[] = [];
    if (defaultEntryName && groupsByName.has(defaultEntryName)) {
      orderedEntries.push(defaultEntryName);
    }
    for (const name of graph.entryNames) {
      if (name !== defaultEntryName && !hiddenGroupNames.has(name)) orderedEntries.push(name);
    }

    const orderedEntrySet = new Set(orderedEntries);
    const subgroups = graph.reachableNames.filter(
      (name) => !orderedEntrySet.has(name) && !hiddenGroupNames.has(name)
    );
    return { entryGroupNames: orderedEntries, subgroupNames: subgroups };
  }, [
    mode,
    defaultEntryName,
    graph.entryNames,
    graph.reachableNames,
    groupsByName,
    hiddenGroupNames,
  ]);

  const buildFilteredGroup = useCallback(
    (group: ProxyGroup): FilteredGroupMatch => {
      const nameMatches =
        normalizedQuery.length > 0 && group.name.toLowerCase().includes(normalizedQuery);
      let list = group.all.filter((memberName) => {
        const node = nodes[memberName];
        if (hideTimeout && node && node.delay === 0) return false;
        if (!normalizedQuery || nameMatches) return true;
        return memberName.toLowerCase().includes(normalizedQuery);
      });

      if (sortMode === "delay") {
        list = [...list].sort((a, b) => delayRank(nodes[a]?.delay) - delayRank(nodes[b]?.delay));
      } else if (sortMode === "name") {
        list = [...list].sort((a, b) => a.localeCompare(b));
      }

      const matchedMember =
        normalizedQuery.length > 0 &&
        group.all.some((memberName) => memberName.toLowerCase().includes(normalizedQuery));
      const matchesQuery = normalizedQuery.length === 0 || nameMatches || matchedMember;

      return {
        card: { ...group, filteredAll: list },
        matchesQuery,
        matchedMember,
      };
    },
    [hideTimeout, nodes, normalizedQuery, sortMode]
  );

  const visibleEntries = useMemo(
    () => collectVisibleGroups(entryGroupNames, groupsByName, buildFilteredGroup),
    [entryGroupNames, groupsByName, buildFilteredGroup]
  );

  const visibleSubgroups = useMemo(
    () => collectVisibleGroups(subgroupNames, groupsByName, buildFilteredGroup),
    [subgroupNames, groupsByName, buildFilteredGroup]
  );

  const orphanGroups = useMemo(
    () =>
      graph.orphanNames
        .filter((name) => !hiddenGroupNames.has(name) && !claimedGroupNames.has(name))
        .map((name) => groupsByName.get(name))
        .filter((group): group is ProxyGroup => Boolean(group)),
    [graph.orphanNames, groupsByName, hiddenGroupNames, claimedGroupNames]
  );

  const autoGroups = useMemo(() => groups.filter((group) => isAutoGroupType(group.type)), [groups]);

  const orphanSearchMatches = useMemo(() => {
    if (!normalizedQuery) return 0;
    return orphanGroups.filter(
      (group) =>
        group.name.toLowerCase().includes(normalizedQuery) ||
        group.all.some((member) => member.toLowerCase().includes(normalizedQuery))
    ).length;
  }, [orphanGroups, normalizedQuery]);

  const hasPinFailure = useMemo(() => autoGroups.some((group) => isPinFailed(group)), [autoGroups]);

  const isDefaultExpanded = useCallback(
    (group: FilteredProxyGroup) => {
      if (mode === "global") return true;
      if (group.name === defaultEntryName && !isAutoGroupType(group.type)) return true;
      return false;
    },
    [mode, defaultEntryName]
  );

  const isGroupExpanded = useCallback(
    (group: FilteredProxyGroup, matchedMember: boolean) => {
      if (normalizedQuery.length > 0 && matchedMember) return true;
      if (group.name in expandedOverrides) return expandedOverrides[group.name];
      return isDefaultExpanded(group);
    },
    [expandedOverrides, isDefaultExpanded, normalizedQuery]
  );

  const handleToggleExpand = useCallback(
    (group: FilteredProxyGroup) => {
      setExpandedOverrides((prev) => {
        const current = group.name in prev ? prev[group.name] : isDefaultExpanded(group);
        return { ...prev, [group.name]: !current };
      });
    },
    [isDefaultExpanded]
  );

  const handleJumpToGroup = useCallback((groupName: string) => {
    setExpandedOverrides((prev) => ({ ...prev, [groupName]: true }));
    setHighlightedGroup(groupName);
    if (highlightTimerRef.current) clearTimeout(highlightTimerRef.current);
    highlightTimerRef.current = setTimeout(() => {
      setHighlightedGroup((current) => (current === groupName ? null : current));
    }, 1600);

    requestAnimationFrame(() => {
      const el = cardRefs.current.get(groupName);
      el?.scrollIntoView({ behavior: "smooth", block: "nearest" });
    });
  }, []);

  const setCardRef = useCallback((groupName: string) => {
    return (el: HTMLElement | null) => {
      if (el) cardRefs.current.set(groupName, el);
      else cardRefs.current.delete(groupName);
    };
  }, []);

  let emptyMessage = t("proxies.empty.noGroups");
  if (!coreRunning) {
    emptyMessage = t("proxies.empty.coreStopped");
  } else if (normalizedQuery && visibleEntries.length === 0 && visibleSubgroups.length === 0) {
    emptyMessage = t("proxies.empty.noSearchResults");
  } else if (mode === "rule" && orphanGroups.length > 0) {
    emptyMessage = t("proxies.empty.noRuleTargets");
  }

  const showToolbar = mode !== "direct";
  const hasVisibleGroups = visibleEntries.length > 0 || visibleSubgroups.length > 0;
  const diagnosticsBadgeCount = orphanSearchMatches > 0 ? orphanSearchMatches : orphanGroups.length;

  return (
    <PageContainer className="space-y-5 pb-6">
      <PageHeader
        title={t("proxies.pageTitle")}
        actions={
          <ToolbarGroup>
            <Button size="sm" variant="ghost" onClick={handleOpenTargetDiagnostics}>
              {t("targetDiagnostics.openButton")}
            </Button>
            <Button size="sm" variant="ghost" onClick={openDiagnostics}>
              {t("proxies.diagnostics.button")}
              {(diagnosticsBadgeCount > 0 || hasPinFailure) && (
                <Badge variant={hasPinFailure ? "danger" : "warning"} mono className="ml-0.5">
                  {diagnosticsBadgeCount > 0 ? diagnosticsBadgeCount : "!"}
                </Badge>
              )}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => openNodeHealth(null)}>
              {t("proxies.nodeHealth.button")}
              {unhealthyNodeCount > 0 && (
                <Badge variant="danger" mono className="ml-0.5">
                  {unhealthyNodeCount}
                </Badge>
              )}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => openPolicy()}>
              {t("proxies.customGroups")}
              {customGroupCount > 0 && (
                <Badge variant="neutral" mono className="ml-0.5">
                  {customGroupCount}
                </Badge>
              )}
            </Button>
            <span className="mx-0.5 h-4 w-px bg-line" aria-hidden="true" />
            <SegmentedControl
              value={mode}
              ariaLabel={t("proxies.modeAriaLabel")}
              options={PROXY_MODE_OPTIONS}
              onChange={(m) => void setMode(m)}
            />
          </ToolbarGroup>
        }
      />

      <RouteSummary
        mode={mode}
        route={defaultRoute}
        groupsByName={groupsByName}
        nodes={nodes}
        coreRunning={coreRunning}
        labelFor={labelFor}
        hiddenGroupNames={hiddenGroupNames}
        onJumpToGroup={mode === "rule" ? handleJumpToGroup : undefined}
        onTestGroup={(groupName) => void testGroupDelay(groupName)}
      />

      {showToolbar && (
        <Toolbar className="justify-between">
          <SearchInput
            value={query}
            onChange={setQuery}
            ariaLabel={t("proxies.searchAriaLabel")}
            placeholder={t("proxies.searchPlaceholder")}
            className="w-64"
          />
          <ToolbarGroup>
            <Button size="sm" variant="ghost" onClick={cycleSort}>
              <Icon icon={ArrowDownUp} />
              {sortLabel}
            </Button>
            <Button
              size="sm"
              variant={hideTimeout ? "secondary" : "ghost"}
              aria-pressed={hideTimeout}
              onClick={() => setHideTimeout((v) => !v)}
            >
              <Icon icon={EyeOff} />
              {t("proxies.hideTimeout")}
            </Button>
          </ToolbarGroup>
        </Toolbar>
      )}

      {mode !== "direct" && (
        <div className="space-y-6">
          {!hasVisibleGroups && <EmptyState className="py-16">{emptyMessage}</EmptyState>}

          {visibleEntries.length > 0 && (
            <div className="divide-y divide-line border-y border-line">
              {visibleEntries.map(({ card, matchedMember }) => (
                <GroupCard
                  key={card.name}
                  group={card}
                  allGroupsByName={groupsByName}
                  expanded={isGroupExpanded(card, matchedMember)}
                  highlighted={highlightedGroup === card.name}
                  canJumpToSubgroup={mode === "rule"}
                  labelFor={labelFor}
                  hiddenGroupNames={hiddenGroupNames}
                  healthNodeNames={healthNodeNames}
                  onToggleExpand={() => handleToggleExpand(card)}
                  onJumpToGroup={handleJumpToGroup}
                  onOpenNodeHealth={openNodeHealth}
                  sectionRef={setCardRef(card.name)}
                />
              ))}
            </div>
          )}

          {visibleSubgroups.length > 0 && (
            <div className="space-y-2">
              <SectionLabel>{t("proxies.sections.subgroups")}</SectionLabel>
              <div className="divide-y divide-line border-y border-line">
                {visibleSubgroups.map(({ card, matchedMember }) => (
                  <GroupCard
                    key={card.name}
                    group={card}
                    allGroupsByName={groupsByName}
                    expanded={isGroupExpanded(card, matchedMember)}
                    highlighted={highlightedGroup === card.name}
                    canJumpToSubgroup={mode === "rule"}
                    labelFor={labelFor}
                    hiddenGroupNames={hiddenGroupNames}
                    healthNodeNames={healthNodeNames}
                    onToggleExpand={() => handleToggleExpand(card)}
                    onJumpToGroup={handleJumpToGroup}
                    onOpenNodeHealth={openNodeHealth}
                    sectionRef={setCardRef(card.name)}
                  />
                ))}
              </div>
            </div>
          )}
        </div>
      )}

      {coreRunning && proxyProviders.length > 0 && (
        <div className="space-y-2">
          <SectionLabel>{t("proxies.sections.proxyProviders")}</SectionLabel>
          <ListGroup>
            {proxyProviders.map((provider) => {
              const info = provider.subscriptionInfo;
              const isBusy = busyProviders.has(provider.name);
              const isInline = provider.vehicleType.toLowerCase() === "inline";
              return (
                <ListRow key={provider.name} dense>
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="truncate text-body font-medium text-fg">
                        {provider.name}
                      </span>
                      <Badge variant="neutral">{provider.vehicleType}</Badge>
                      <Num className="text-caption text-fg-muted">
                        {t("proxies.providers.nodeCount", { count: provider.proxyCount })}
                      </Num>
                    </div>
                    <div className="mt-0.5 flex flex-wrap items-center gap-x-2 text-caption text-fg-muted">
                      {provider.updatedAt && <span>{formatRelativeTime(provider.updatedAt)}</span>}
                      {info && info.total > 0 && (
                        <Num>
                          {formatBytes(info.upload + info.download)} / {formatBytes(info.total)}
                        </Num>
                      )}
                      {info?.expire && info.expire > 0 && (
                        <Num>
                          {t("proxies.providers.expireAt", {
                            date: formatExpireDate(info.expire),
                          })}
                        </Num>
                      )}
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-1.5">
                    <Button
                      size="xs"
                      variant="ghost"
                      disabled={isBusy}
                      aria-label={t("proxies.providers.healthcheckAria", {
                        name: provider.name,
                      })}
                      onClick={() => runProviderAction(provider.name, healthcheckProxyProvider)}
                    >
                      <Icon icon={Activity} />
                      {t("proxies.providers.healthcheck")}
                    </Button>
                    <Button
                      size="xs"
                      variant="secondary"
                      disabled={isBusy || isInline}
                      aria-label={t("proxies.providers.refreshAria", {
                        name: provider.name,
                      })}
                      onClick={() => runProviderAction(provider.name, updateProxyProvider)}
                    >
                      <Icon icon={RefreshCw} />
                      {t("proxies.providers.refresh")}
                    </Button>
                  </div>
                </ListRow>
              );
            })}
          </ListGroup>
        </div>
      )}

      <DiagnosticsDrawer
        open={diagnosticsOpen}
        onClose={() => setDiagnosticsOpen(false)}
        orphanGroups={orphanGroups}
        ruleCountByGroup={graph.ruleCountByGroup}
        autoGroups={autoGroups}
        onJumpToGroup={mode === "rule" ? handleJumpToGroup : undefined}
      />

      <NodeHealthDrawer
        open={healthOpen}
        onClose={() => setHealthOpen(false)}
        initialNode={healthNode}
        coreRunning={coreRunning}
        switchableGroupForNode={switchableGroupForNode}
        activeNodeInGroup={activeNodeInGroup}
        onSelectNode={selectProxy}
      />
    </PageContainer>
  );
}
