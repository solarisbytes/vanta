import { useEffect, useMemo, useRef, useState } from "react";
import { ArrowDown, ArrowUp, Check, ChevronDown, ChevronRight, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  EmptyState,
  FOCUS_RING_INSET_CLASS,
  FormField,
  Icon,
  InlineAlert,
  Input,
  LatencyValue,
  Num,
  SearchInput,
  SectionLabel,
  SegmentedControl,
  Select,
  ToggleChip,
  UnstyledButton,
  VirtualList,
} from "@/components/ui";
import { cn } from "@/lib/cn";
import { isInfoNode } from "@/lib/infoNodes";
import { matchesEgress, normalizeTokens, validateOptionalHttpUrl } from "@/lib/policyModel";
import { REGION_TOKEN_PRESETS } from "@/lib/policyTemplates";
import type { Egress, NodeRef, Policy, PolicyTopology, ProxyNode, Scheduler } from "@/types/vanta";

type FilterEgress = Extract<Egress, { kind: "filter" }>;
type ManualEgress = Extract<Egress, { kind: "manual" }>;

function splitInputTokens(raw: string): string[] {
  return raw
    .split(/[,，\s]+/)
    .map((item) => item.trim())
    .filter(Boolean);
}

function parseUintField(raw: string, min: number): number | null {
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const value = Number(trimmed);
  if (!Number.isSafeInteger(value) || value < min || value > 0xffff_ffff) return null;
  return value;
}

function isSameNodeRef(a: NodeRef, b: NodeRef): boolean {
  if (a.kind !== b.kind) return false;
  if (a.kind === "node" && b.kind === "node") return a.name === b.name;
  if (a.kind === "policy" && b.kind === "policy") return a.id === b.id;
  return false;
}

export function PolicyEgressSection({
  policyId,
  egress,
  scheduler,
  otherPolicies,
  topology,
  previewNodes,
  runtimeNodes,
  coreRunning,
  fieldError,
  fieldWarning,
  onChangeEgress,
  onChangeScheduler,
}: {
  policyId: string;
  egress: Egress;
  scheduler: Scheduler;
  otherPolicies: readonly Policy[];
  topology: PolicyTopology | null;
  previewNodes: readonly string[];
  runtimeNodes: Record<string, ProxyNode>;
  coreRunning: boolean;
  fieldError: (field: string) => string | undefined;
  fieldWarning: (field: string) => string | undefined;
  onChangeEgress: (next: Egress) => void;
  onChangeScheduler: (next: Scheduler) => void;
}) {
  const { t } = useTranslation();

  // Preserve both filter and manual drafts locally so toggling between modes never loses input.
  const [savedFilter, setSavedFilter] = useState<FilterEgress>(() =>
    egress.kind === "filter" ? egress : { kind: "filter", include: [], exclude: [] }
  );
  const [savedManual, setSavedManual] = useState<ManualEgress>(() =>
    egress.kind === "manual" ? egress : { kind: "manual", nodes: [] }
  );

  const [tokenInput, setTokenInput] = useState("");
  const [excludeInput, setExcludeInput] = useState("");
  const [manualQuery, setManualQuery] = useState("");
  const lastManualClickRef = useRef<string | null>(null);
  const [previewExpanded, setPreviewExpanded] = useState(true);
  const [advancedFilterOpen, setAdvancedFilterOpen] = useState(() =>
    egress.kind === "filter"
      ? Boolean(
          egress.exclude.length > 0 || egress.customFilter?.trim() || egress.customExclude?.trim()
        )
      : false
  );
  const [schedulerAdvancedOpen, setSchedulerAdvancedOpen] = useState(() =>
    scheduler.kind !== "select" ? Boolean(scheduler.url?.trim()) : false
  );
  const [intervalText, setIntervalText] = useState(() =>
    scheduler.kind !== "select" ? String(scheduler.interval) : "600"
  );
  const [toleranceText, setToleranceText] = useState(() =>
    scheduler.kind === "url-test" ? String(scheduler.tolerance) : "150"
  );

  useEffect(() => {
    if (scheduler.kind === "select") return;
    setIntervalText((prev) =>
      parseUintField(prev, 1) === scheduler.interval ? prev : String(scheduler.interval)
    );
    if (scheduler.kind === "url-test") {
      setToleranceText((prev) =>
        parseUintField(prev, 0) === scheduler.tolerance ? prev : String(scheduler.tolerance)
      );
    }
  }, [scheduler]);

  const policyMap = useMemo(() => new Map(otherPolicies.map((p) => [p.id, p])), [otherPolicies]);

  const updateFilter = (next: FilterEgress) => {
    setSavedFilter(next);
    onChangeEgress(next);
  };

  const updateManual = (next: ManualEgress) => {
    setSavedManual(next);
    onChangeEgress(next);
  };

  const handleModeSwitch = (nextKind: "filter" | "manual") => {
    if (nextKind === egress.kind) return;
    lastManualClickRef.current = null;
    if (egress.kind === "filter") {
      setSavedFilter(egress);
      onChangeEgress(savedManual);
    } else {
      setSavedManual(egress);
      onChangeEgress(savedFilter);
    }
  };

  const matchedNodes = useMemo(
    () => matchesEgress(egress, previewNodes, policyMap),
    [egress, previewNodes, policyMap]
  );

  // Map static node name -> source subscription label for clarity in multi-subscription setups.
  const nodeSourceLabel = useMemo(() => {
    const map = new Map<string, string>();
    if (!topology || topology.sources.length < 2) return map;
    for (const src of topology.sources) {
      for (const name of src.proxies) {
        if (!map.has(name)) map.set(name, src.label);
      }
    }
    return map;
  }, [topology]);

  const staticNodeSet = useMemo(() => new Set(topology?.staticNodes ?? []), [topology]);

  // Manual node references are validated against `topology.staticNodes` (Mihomo rejects
  // non-static / provider node names in `proxies:`), so candidates always come from the
  // composed subscription's static node list in original order with info nodes excluded;
  // `runtimeNodes` is only used to look up live latency.
  const manualCandidates = useMemo(() => {
    const q = manualQuery.trim().toLowerCase();
    const base = topology?.staticNodes ?? [];
    const seen = new Set<string>();
    return base.filter((raw) => {
      const name = raw.trim();
      if (!name || seen.has(name)) return false;
      seen.add(name);
      if (isInfoNode(name)) return false;
      if (q && !name.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [topology, manualQuery]);

  const { selectedManualNodeSet, selectedManualPolicySet } = useMemo(() => {
    const nodeSet = new Set<string>();
    const policySet = new Set<string>();
    if (egress.kind === "manual") {
      for (const ref of egress.nodes) {
        if (ref.kind === "node") nodeSet.add(ref.name);
        else policySet.add(ref.id);
      }
    }
    return { selectedManualNodeSet: nodeSet, selectedManualPolicySet: policySet };
  }, [egress]);

  const visibleSelectedCount = useMemo(
    () => manualCandidates.filter((name) => selectedManualNodeSet.has(name)).length,
    [manualCandidates, selectedManualNodeSet]
  );

  const visibleUnselectedCount = manualCandidates.length - visibleSelectedCount;

  const isProviderOnlyManual = Boolean(
    topology?.hasProxyProviders && topology.staticNodes.length === 0
  );

  const enabledOtherPolicies = useMemo(
    () => otherPolicies.filter((p) => p.id !== policyId && p.enabled && p.name.trim()),
    [otherPolicies, policyId]
  );

  const toggleRegionPreset = (tokens: readonly string[]) => {
    if (egress.kind !== "filter") return;
    const current = normalizeTokens(egress.include);
    const allPresent = tokens.every((tok) => current.includes(tok));
    const next = allPresent
      ? current.filter((tok) => !tokens.includes(tok))
      : normalizeTokens([...current, ...tokens]);
    updateFilter({ ...egress, include: next });
  };

  const addIncludeToken = () => {
    if (egress.kind !== "filter") return;
    const parts = splitInputTokens(tokenInput);
    if (parts.length === 0) return;
    updateFilter({ ...egress, include: normalizeTokens([...egress.include, ...parts]) });
    setTokenInput("");
  };

  const addExcludeToken = () => {
    if (egress.kind !== "filter") return;
    const parts = splitInputTokens(excludeInput);
    if (parts.length === 0) return;
    updateFilter({ ...egress, exclude: normalizeTokens([...egress.exclude, ...parts]) });
    setExcludeInput("");
  };

  const handleSchedulerKindChange = (kind: Scheduler["kind"]) => {
    const prevUrl = scheduler.kind === "select" ? undefined : scheduler.url;
    const prevInterval = scheduler.kind === "select" ? 600 : scheduler.interval || 600;
    const prevTolerance = scheduler.kind === "url-test" ? scheduler.tolerance : 150;
    if (kind === "select") {
      onChangeScheduler({ kind: "select" });
    } else if (kind === "url-test") {
      onChangeScheduler({
        kind: "url-test",
        interval: prevInterval,
        tolerance: prevTolerance,
        url: prevUrl,
      });
    } else {
      onChangeScheduler({ kind, interval: prevInterval, url: prevUrl });
    }
  };

  const toggleManualRef = (ref: NodeRef) => {
    if (egress.kind !== "manual") return;
    const isSelected = egress.nodes.some((n) => isSameNodeRef(n, ref));
    const next = isSelected
      ? egress.nodes.filter((n) => !isSameNodeRef(n, ref))
      : [...egress.nodes, ref];
    updateManual({ kind: "manual", nodes: next });
  };

  const handleManualCandidateClick = (nodeName: string, index: number, shiftKey: boolean) => {
    if (egress.kind !== "manual") return;
    const currentlySelected = selectedManualNodeSet.has(nodeName);
    const shouldSelect = !currentlySelected;

    if (shiftKey && lastManualClickRef.current) {
      const anchorIdx = manualCandidates.indexOf(lastManualClickRef.current);
      if (anchorIdx >= 0) {
        const start = Math.min(anchorIdx, index);
        const end = Math.max(anchorIdx, index);
        const range = manualCandidates.slice(start, end + 1);
        const rangeSet = new Set(range);
        const next = shouldSelect
          ? [
              ...egress.nodes,
              ...range
                .filter((name) => !selectedManualNodeSet.has(name))
                .map((name): NodeRef => ({ kind: "node", name })),
            ]
          : egress.nodes.filter((n) => !(n.kind === "node" && rangeSet.has(n.name)));
        updateManual({ kind: "manual", nodes: next });
        lastManualClickRef.current = nodeName;
        return;
      }
    }

    lastManualClickRef.current = nodeName;
    toggleManualRef({ kind: "node", name: nodeName });
  };

  const selectAllVisibleManual = () => {
    if (egress.kind !== "manual" || visibleUnselectedCount === 0) return;
    lastManualClickRef.current = null;
    const additions = manualCandidates
      .filter((name) => !selectedManualNodeSet.has(name))
      .map((name): NodeRef => ({ kind: "node", name }));
    updateManual({ kind: "manual", nodes: [...egress.nodes, ...additions] });
  };

  const deselectVisibleManual = () => {
    if (egress.kind !== "manual" || visibleSelectedCount === 0) return;
    lastManualClickRef.current = null;
    const visibleSet = new Set(manualCandidates);
    updateManual({
      kind: "manual",
      nodes: egress.nodes.filter((n) => !(n.kind === "node" && visibleSet.has(n.name))),
    });
  };

  const clearAllManual = () => {
    if (egress.kind !== "manual" || egress.nodes.length === 0) return;
    lastManualClickRef.current = null;
    updateManual({ kind: "manual", nodes: [] });
  };

  const hasCustomRegex =
    egress.kind === "filter" &&
    Boolean(egress.customFilter?.trim() || egress.customExclude?.trim());

  const showAdvancedFilter =
    advancedFilterOpen ||
    Boolean(fieldError("egress.customFilter") || fieldError("egress.customExclude"));

  const schedulerUrlError =
    scheduler.kind !== "select" && !validateOptionalHttpUrl(scheduler.url)
      ? t("policies.validation.schedulerUrlInvalid")
      : fieldError("scheduler.url");

  const showSchedulerAdvanced = schedulerAdvancedOpen || Boolean(schedulerUrlError);

  return (
    <section className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <SectionLabel>{t("policies.detail.egress.title")}</SectionLabel>
        <SegmentedControl<"filter" | "manual">
          value={egress.kind}
          ariaLabel={t("policies.detail.egress.modeAria")}
          options={[
            { id: "filter", label: t("policies.detail.egress.filterMode") },
            { id: "manual", label: t("policies.detail.egress.manualMode") },
          ]}
          onChange={handleModeSwitch}
        />
      </div>

      <div className="space-y-4 border-t border-line pt-3.5">
        {egress.kind === "filter" ? (
          <div className="space-y-3">
            <div className="flex flex-wrap gap-1.5">
              {REGION_TOKEN_PRESETS.map((preset) => {
                const active = preset.tokens.every((tok) => egress.include.includes(tok));
                return (
                  <ToggleChip
                    key={preset.id}
                    active={active}
                    onClick={() => toggleRegionPreset(preset.tokens)}
                  >
                    {t(preset.labelKey)}
                  </ToggleChip>
                );
              })}
            </div>

            <div className="flex items-center gap-2">
              <Input
                size="sm"
                aria-label={t("policies.detail.egress.tokenInputAria")}
                value={tokenInput}
                onChange={(e) => setTokenInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !e.nativeEvent.isComposing) {
                    e.preventDefault();
                    addIncludeToken();
                  }
                }}
                onBlur={addIncludeToken}
                placeholder={t("policies.detail.egress.tokenInputPlaceholder")}
                containerClassName="min-w-0 flex-1"
              />
              <Button size="sm" variant="secondary" onClick={addIncludeToken}>
                {t("policies.detail.egress.addToken")}
              </Button>
            </div>

            {egress.include.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {egress.include.map((tok) => (
                  <Badge key={tok} variant="neutral" className="gap-1 pr-1">
                    <span>{tok}</span>
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      aria-label={t("policies.detail.egress.removeTokenAria", { token: tok })}
                      onClick={() =>
                        updateFilter({
                          ...egress,
                          include: egress.include.filter((item) => item !== tok),
                        })
                      }
                    >
                      <Icon icon={X} size="xs" />
                    </Button>
                  </Badge>
                ))}
              </div>
            )}

            {fieldError("egress.include") && (
              <p className="text-caption text-danger">{fieldError("egress.include")}</p>
            )}

            <div className="border-t border-line pt-2">
              <Button
                size="xs"
                variant="ghost"
                onClick={() => setAdvancedFilterOpen((prev) => !prev)}
              >
                <Icon icon={showAdvancedFilter ? ChevronDown : ChevronRight} size="xs" />
                {t("policies.detail.egress.advancedTitle")}
              </Button>
              {showAdvancedFilter && (
                <div className="mt-2.5 space-y-2.5">
                  <FormField
                    label={t("policies.detail.egress.customFilterLabel")}
                    error={fieldError("egress.customFilter")}
                  >
                    <Input
                      size="sm"
                      mono
                      aria-label={t("policies.detail.egress.customFilterLabel")}
                      value={egress.customFilter ?? ""}
                      onChange={(e) =>
                        updateFilter({
                          ...egress,
                          customFilter: e.target.value || undefined,
                        })
                      }
                      placeholder={t("policies.detail.egress.filterRegexPlaceholder")}
                    />
                  </FormField>

                  <div className="space-y-1.5">
                    <div className="flex items-center gap-2">
                      <Input
                        size="sm"
                        aria-label={t("policies.detail.egress.excludeTokenAria")}
                        value={excludeInput}
                        onChange={(e) => setExcludeInput(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" && !e.nativeEvent.isComposing) {
                            e.preventDefault();
                            addExcludeToken();
                          }
                        }}
                        onBlur={addExcludeToken}
                        placeholder={t("policies.detail.egress.excludeTokenPlaceholder")}
                        containerClassName="min-w-0 flex-1"
                      />
                      <Button size="sm" variant="secondary" onClick={addExcludeToken}>
                        {t("policies.detail.egress.addToken")}
                      </Button>
                    </div>
                    {egress.exclude.length > 0 && (
                      <div className="flex flex-wrap gap-1.5">
                        {egress.exclude.map((tok) => (
                          <Badge key={tok} variant="neutral" className="gap-1 pr-1">
                            <span>{tok}</span>
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              aria-label={t("policies.detail.egress.removeTokenAria", {
                                token: tok,
                              })}
                              onClick={() =>
                                updateFilter({
                                  ...egress,
                                  exclude: egress.exclude.filter((item) => item !== tok),
                                })
                              }
                            >
                              <Icon icon={X} size="xs" />
                            </Button>
                          </Badge>
                        ))}
                      </div>
                    )}
                  </div>

                  <FormField
                    label={t("policies.detail.egress.customExcludeLabel")}
                    error={fieldError("egress.customExclude")}
                  >
                    <Input
                      size="sm"
                      mono
                      aria-label={t("policies.detail.egress.customExcludeLabel")}
                      value={egress.customExclude ?? ""}
                      onChange={(e) =>
                        updateFilter({
                          ...egress,
                          customExclude: e.target.value || undefined,
                        })
                      }
                      placeholder={t("policies.detail.egress.excludeRegexPlaceholder")}
                    />
                  </FormField>
                </div>
              )}
            </div>

            {hasCustomRegex && (
              <InlineAlert variant="warning">
                {t("policies.detail.egress.customRegexNotice")}
              </InlineAlert>
            )}

            {/* Live matched nodes preview */}
            <div className="space-y-1.5 border-t border-line pt-2">
              <div className="flex flex-wrap items-center justify-between gap-2 text-caption text-fg-muted">
                <div className="flex items-center gap-2">
                  <span>
                    {t("policies.detail.egress.matchedCount", { count: matchedNodes.length })}
                  </span>
                  {!coreRunning && topology?.hasProxyProviders && (
                    <span className="text-warning">
                      {t("policies.detail.egress.offlineProviderHint")}
                    </span>
                  )}
                </div>
                <Button
                  size="xs"
                  variant="ghost"
                  onClick={() => setPreviewExpanded((prev) => !prev)}
                >
                  {previewExpanded
                    ? t("policies.detail.egress.collapsePreview")
                    : t("policies.detail.egress.expandPreview")}
                  <Icon icon={previewExpanded ? ChevronDown : ChevronRight} size="xs" />
                </Button>
              </div>
              {previewExpanded && (
                <div className="max-h-40 divide-y divide-line overflow-y-auto border-y border-line">
                  {matchedNodes.length === 0 ? (
                    <EmptyState className="py-3 text-caption">
                      {t("policies.detail.egress.noMatchedNodes")}
                    </EmptyState>
                  ) : (
                    matchedNodes.map((nodeName) => {
                      const rt = coreRunning ? runtimeNodes[nodeName] : undefined;
                      const src = nodeSourceLabel.get(nodeName);
                      return (
                        <div
                          key={nodeName}
                          className="flex items-center justify-between gap-2 px-1 py-1.5 text-xs"
                        >
                          <div className="flex min-w-0 items-center gap-2">
                            <span className="truncate text-fg">{nodeName}</span>
                            {src && <Badge variant="neutral">{src}</Badge>}
                          </div>
                          <LatencyValue
                            delay={rt?.delay ?? null}
                            timeoutLabel={t("proxies.actions.timeout")}
                          />
                        </div>
                      );
                    })
                  )}
                </div>
              )}
            </div>
          </div>
        ) : (
          <div className="space-y-3">
            {/* Ordered selected nodes */}
            <div className="space-y-1.5">
              <div className="flex items-center justify-between gap-2">
                <span className="text-caption font-medium text-fg-secondary">
                  {t("policies.detail.egress.selectedCount", { count: egress.nodes.length })}
                </span>
                {egress.nodes.length > 0 && (
                  <Button size="xs" variant="ghost" onClick={clearAllManual}>
                    {t("policies.detail.egress.clearSelected")}
                  </Button>
                )}
              </div>
              {fieldError("egress.nodes") && (
                <p className="text-caption text-danger">{fieldError("egress.nodes")}</p>
              )}
              {fieldWarning("egress.nodes") && (
                <p className="text-caption text-warning">{fieldWarning("egress.nodes")}</p>
              )}
              {egress.nodes.length > 0 && (
                <div className="max-h-40 divide-y divide-line overflow-y-auto border-y border-line">
                  {egress.nodes.map((ref, idx, allNodes) => {
                    const label =
                      ref.kind === "node" ? ref.name : (policyMap.get(ref.id)?.name ?? ref.id);
                    const missingStatic =
                      ref.kind === "node" && topology && !staticNodeSet.has(ref.name);
                    return (
                      <div
                        key={`${ref.kind}:${ref.kind === "node" ? ref.name : ref.id}`}
                        className="flex items-center justify-between gap-2 px-1 py-1.5 text-xs"
                      >
                        <div className="flex min-w-0 items-center gap-2">
                          <Num className="w-4 text-right text-caption text-fg-muted">{idx + 1}</Num>
                          <span className="truncate text-fg">{label}</span>
                          {ref.kind === "policy" && (
                            <Badge variant="neutral">
                              {t("policies.detail.usage.policyPrefix")}
                            </Badge>
                          )}
                          {missingStatic && (
                            <Badge variant="danger">
                              {t("policies.detail.egress.missingStaticBadge")}
                            </Badge>
                          )}
                        </div>
                        <div className="flex shrink-0 items-center gap-0.5">
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            aria-label={t("policies.detail.egress.moveUpAria")}
                            disabled={idx === 0}
                            onClick={() => {
                              const next = [...egress.nodes];
                              const [item] = next.splice(idx, 1);
                              next.splice(idx - 1, 0, item);
                              updateManual({ kind: "manual", nodes: next });
                            }}
                          >
                            <Icon icon={ArrowUp} size="xs" />
                          </Button>
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            aria-label={t("policies.detail.egress.moveDownAria")}
                            disabled={idx === allNodes.length - 1}
                            onClick={() => {
                              const next = [...egress.nodes];
                              const [item] = next.splice(idx, 1);
                              next.splice(idx + 1, 0, item);
                              updateManual({ kind: "manual", nodes: next });
                            }}
                          >
                            <Icon icon={ArrowDown} size="xs" />
                          </Button>
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            aria-label={t("policies.detail.egress.removeNodeAria", { name: label })}
                            onClick={() => {
                              if (ref.kind === "node" && lastManualClickRef.current === ref.name) {
                                lastManualClickRef.current = null;
                              }
                              updateManual({
                                kind: "manual",
                                nodes: egress.nodes.filter((_, i) => i !== idx),
                              });
                            }}
                          >
                            <Icon icon={X} size="xs" />
                          </Button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>

            {enabledOtherPolicies.length > 0 && (
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="text-caption text-fg-muted">
                  {t("policies.detail.egress.includePoliciesLabel")}:
                </span>
                {enabledOtherPolicies.map((other) => {
                  const active = selectedManualPolicySet.has(other.id);
                  return (
                    <ToggleChip
                      key={other.id}
                      active={active}
                      onClick={() => toggleManualRef({ kind: "policy", id: other.id })}
                    >
                      {other.name}
                    </ToggleChip>
                  );
                })}
              </div>
            )}

            {/* Candidate node picker */}
            {isProviderOnlyManual ? (
              <InlineAlert
                variant="warning"
                action={
                  <Button size="xs" variant="secondary" onClick={() => handleModeSwitch("filter")}>
                    {t("policies.detail.egress.switchToFilter")}
                  </Button>
                }
              >
                {t("policies.detail.egress.providerOnlyManualHint")}
              </InlineAlert>
            ) : (
              <div className="space-y-2">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <SearchInput
                    value={manualQuery}
                    onChange={setManualQuery}
                    ariaLabel={t("policies.detail.egress.searchNodesPlaceholder")}
                    placeholder={t("policies.detail.egress.searchNodesPlaceholder")}
                    className="w-56"
                  />
                  {manualCandidates.length > 0 && (
                    <div className="flex items-center gap-1.5">
                      <Button
                        size="xs"
                        variant="secondary"
                        disabled={visibleUnselectedCount === 0}
                        onClick={selectAllVisibleManual}
                      >
                        {t("policies.detail.egress.selectAllVisible", {
                          count: visibleUnselectedCount || manualCandidates.length,
                        })}
                      </Button>
                      {visibleSelectedCount > 0 && (
                        <Button size="xs" variant="ghost" onClick={deselectVisibleManual}>
                          {t("policies.detail.egress.deselectVisible")}
                        </Button>
                      )}
                    </div>
                  )}
                </div>
                <div className="flex h-52 flex-col border-y border-line">
                  <VirtualList
                    items={manualCandidates}
                    estimateSize={32}
                    empty={
                      <EmptyState className="py-4 text-caption">
                        {!manualQuery.trim() && topology && topology.staticNodes.length === 0
                          ? t("policies.detail.egress.noStaticNodes")
                          : t("policies.detail.egress.noMatchedNodes")}
                      </EmptyState>
                    }
                    renderItem={(nodeName, index) => {
                      const selected = selectedManualNodeSet.has(nodeName);
                      const rt = coreRunning ? runtimeNodes[nodeName] : undefined;
                      const src = nodeSourceLabel.get(nodeName);
                      return (
                        <UnstyledButton
                          aria-pressed={selected}
                          onClick={(e) => handleManualCandidateClick(nodeName, index, e.shiftKey)}
                          className={cn(
                            FOCUS_RING_INSET_CLASS,
                            "flex h-full w-full select-none items-center justify-between gap-2 border-b border-line/60 px-2 text-left text-xs transition-colors",
                            selected ? "bg-subtle" : "hover:bg-subtle/50"
                          )}
                        >
                          <div className="flex min-w-0 items-center gap-2">
                            <Icon
                              icon={Check}
                              size="xs"
                              className={selected ? "text-accent" : "text-transparent"}
                            />
                            <span
                              className={cn(
                                "truncate",
                                selected ? "font-medium text-fg" : "text-fg-secondary"
                              )}
                            >
                              {nodeName}
                            </span>
                            {src && <Badge variant="neutral">{src}</Badge>}
                          </div>
                          <div className="flex shrink-0 items-center gap-2">
                            <LatencyValue
                              delay={rt?.delay ?? null}
                              timeoutLabel={t("proxies.actions.timeout")}
                            />
                            <span
                              className={cn(
                                "text-caption",
                                selected ? "font-medium text-accent" : "text-fg-muted"
                              )}
                            >
                              {selected
                                ? t("policies.detail.egress.selected")
                                : t("policies.detail.egress.select")}
                            </span>
                          </div>
                        </UnstyledButton>
                      );
                    }}
                  />
                </div>
              </div>
            )}
          </div>
        )}

        {/* Scheduler */}
        <div className="space-y-2.5 border-t border-line/70 pt-3.5">
          <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
            <FormField label={t("policies.detail.scheduler.label")} error={fieldError("scheduler")}>
              <Select
                size="sm"
                aria-label={t("policies.detail.scheduler.label")}
                value={scheduler.kind}
                onChange={(e) => handleSchedulerKindChange(e.target.value as Scheduler["kind"])}
              >
                <option value="select">{t("policies.scheduler.select")}</option>
                <option value="url-test">{t("policies.scheduler.urlTest")}</option>
                <option value="fallback">{t("policies.scheduler.fallback")}</option>
                <option value="load-balance">{t("policies.scheduler.loadBalance")}</option>
              </Select>
            </FormField>

            {scheduler.kind !== "select" && (
              <FormField label={t("policies.detail.scheduler.intervalLabel")}>
                <Input
                  size="sm"
                  mono
                  type="number"
                  min={1}
                  aria-label={t("policies.detail.scheduler.intervalLabel")}
                  value={intervalText}
                  onChange={(e) => {
                    const raw = e.target.value;
                    setIntervalText(raw);
                    const num = parseUintField(raw, 1);
                    if (num !== null) {
                      onChangeScheduler({ ...scheduler, interval: num });
                    }
                  }}
                  onBlur={() => setIntervalText(String(scheduler.interval))}
                />
              </FormField>
            )}

            {scheduler.kind === "url-test" && (
              <FormField label={t("policies.detail.scheduler.toleranceLabel")}>
                <Input
                  size="sm"
                  mono
                  type="number"
                  min={0}
                  aria-label={t("policies.detail.scheduler.toleranceLabel")}
                  value={toleranceText}
                  onChange={(e) => {
                    const raw = e.target.value;
                    setToleranceText(raw);
                    const num = parseUintField(raw, 0);
                    if (num !== null) {
                      onChangeScheduler({ ...scheduler, tolerance: num });
                    }
                  }}
                  onBlur={() => setToleranceText(String(scheduler.tolerance))}
                />
              </FormField>
            )}
          </div>

          {scheduler.kind !== "select" && (
            <div>
              <Button
                size="xs"
                variant="ghost"
                onClick={() => setSchedulerAdvancedOpen((prev) => !prev)}
              >
                <Icon icon={showSchedulerAdvanced ? ChevronDown : ChevronRight} size="xs" />
                {t("policies.detail.scheduler.urlAdvanced")}
              </Button>
              {showSchedulerAdvanced && (
                <FormField
                  label={t("policies.detail.scheduler.urlLabel")}
                  error={schedulerUrlError}
                  className="mt-2"
                >
                  <Input
                    size="sm"
                    mono
                    aria-label={t("policies.detail.scheduler.urlLabel")}
                    value={scheduler.url ?? ""}
                    onChange={(e) =>
                      onChangeScheduler({
                        ...scheduler,
                        url: e.target.value || undefined,
                      })
                    }
                    placeholder="https://www.gstatic.com/generate_204"
                  />
                </FormField>
              )}
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
