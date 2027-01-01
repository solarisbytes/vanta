import { useEffect, useMemo, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  ChevronRight,
  Filter,
  Gauge,
  Route,
  Search,
  Trash2,
  Waypoints,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  EmptyState,
  Icon,
  ListGroup,
  ListRow,
  Num,
  SearchInput,
  Switch,
} from "@/components/ui";
import { DeletePolicyDialog } from "./DeletePolicyDialog";
import { computePolicyShadowing, matchesEgress, schedulerSummaryLabel } from "@/lib/policyModel";
import { useAppStore } from "@/stores/useAppStore";
import type {
  CompiledPolicySummary,
  LocalizedDiagnostic,
  OverrideFileV2,
  Policy,
  PolicyTopology,
} from "@/types/vanta";

const EMPTY_HINTS = [
  { icon: Filter, labelKey: "policies.list.emptyHints.filter" },
  { icon: Gauge, labelKey: "policies.list.emptyHints.scheduler" },
  { icon: Route, labelKey: "policies.list.emptyHints.entry" },
] as const;

export function PolicyListView({
  overrides,
  topology,
  previewNodes,
  diagnostics,
  summaries,
  applying,
  onEditPolicy,
  onTogglePolicy,
  onMovePolicy,
  onDeletePolicy,
}: {
  overrides: OverrideFileV2;
  topology: PolicyTopology | null;
  previewNodes: readonly string[];
  diagnostics: readonly LocalizedDiagnostic[];
  summaries: readonly CompiledPolicySummary[];
  applying: boolean;
  onEditPolicy: (id: string) => void;
  onTogglePolicy: (id: string, enabled: boolean) => void;
  onMovePolicy: (id: string, delta: -1 | 1) => void;
  onDeletePolicy: (id: string) => void;
}) {
  const { t } = useTranslation();
  const filterInfoNodes = useAppStore((s) => s.filterInfoNodes);
  const [query, setQuery] = useState("");
  const [deleteTarget, setDeleteTarget] = useState<Policy | null>(null);

  const policyMap = useMemo(
    () => new Map(overrides.policies.map((p) => [p.id, p])),
    [overrides.policies]
  );

  const summaryById = useMemo(() => new Map(summaries.map((s) => [s.id, s])), [summaries]);

  const localShadowing = useMemo(
    () => computePolicyShadowing(overrides, topology),
    [overrides, topology]
  );

  const ruleCountByPolicyId = useMemo(() => {
    const counts = new Map<string, number>();
    for (const rule of overrides.rules) {
      if (!rule.enabled || rule.target.kind !== "policy") continue;
      counts.set(rule.target.id, (counts.get(rule.target.id) ?? 0) + 1);
    }
    return counts;
  }, [overrides.rules]);

  const diagsByPolicyId = useMemo(() => {
    const map = new Map<string, LocalizedDiagnostic[]>();
    for (const d of diagnostics) {
      if (d.owner.kind !== "policy") continue;
      const list = map.get(d.owner.id) ?? [];
      list.push(d);
      map.set(d.owner.id, list);
    }
    return map;
  }, [diagnostics]);

  const normalizedQuery = query.trim().toLowerCase();
  const visibleEntries = useMemo(() => {
    return overrides.policies
      .map((policy, index) => ({ policy, rank: index + 1, index }))
      .filter(
        ({ policy }) => !normalizedQuery || policy.name.toLowerCase().includes(normalizedQuery)
      );
  }, [overrides.policies, normalizedQuery]);

  const renderPolicyBridgeSummary = (policy: Policy): string => {
    if (!policy.enabled) return t("policies.list.disabledLabel");
    const matchedCount = matchesEgress(
      policy.egress,
      previewNodes,
      policyMap,
      filterInfoNodes
    ).length;
    const ruleCount = ruleCountByPolicyId.get(policy.id) ?? 0;
    const mergedCount = policy.mergedGroups?.length ?? 0;
    const pickedRuleCount = policy.matchedRules?.length ?? 0;
    const placementCount = policy.placements?.length ?? 0;

    const entryParts: string[] = [];
    if (ruleCount > 0) entryParts.push(t("policies.list.ruleCount", { count: ruleCount }));
    if (mergedCount > 0) {
      entryParts.push(t("policies.list.mergedGroupCount", { count: mergedCount }));
    }
    if (pickedRuleCount > 0) {
      entryParts.push(t("policies.list.matchedRuleCount", { count: pickedRuleCount }));
    }
    if (placementCount > 0) {
      entryParts.push(t("policies.list.placementCount", { count: placementCount }));
    }

    const entryText =
      entryParts.length > 0 ? entryParts.join(" · ") : t("policies.detail.entryEmpty");
    const egressText = `${t("policies.list.nodeCount", { count: matchedCount })} · ${schedulerSummaryLabel(policy.scheduler)}`;
    return `${entryText}  →  ${egressText}`;
  };

  const isFiltered = normalizedQuery.length > 0;
  const hasPolicies = overrides.policies.length > 0;
  const emptyMessage = hasPolicies ? t("policies.list.noMatch") : t("policies.list.empty");

  useEffect(() => {
    if (!hasPolicies && query !== "") {
      setQuery("");
    }
  }, [hasPolicies, query]);

  return (
    <div className="space-y-3">
      {hasPolicies && (
        <SearchInput
          value={query}
          onChange={setQuery}
          ariaLabel={t("policies.list.searchPlaceholder")}
          placeholder={t("policies.list.searchPlaceholder")}
          className="w-64"
        />
      )}

      {overrides.policies.length >= 2 && (
        <p className="px-1 text-caption text-fg-muted">{t("policies.list.priorityHint")}</p>
      )}

      {!hasPolicies ? (
        <EmptyState icon={Waypoints} className="py-20">
          <div className="flex flex-col items-center gap-3">
            <div className="max-w-md space-y-1.5">
              <p className="text-body font-medium text-fg">{emptyMessage}</p>
              <p className="text-xs leading-5 text-fg-muted">
                {t("policies.list.emptyDescription")}
              </p>
            </div>
            <div className="flex flex-wrap items-center justify-center gap-x-4 gap-y-1.5 text-caption text-fg-muted">
              {EMPTY_HINTS.map((hint) => (
                <span key={hint.labelKey} className="inline-flex items-center gap-1.5">
                  <Icon icon={hint.icon} className="text-fg-muted/80" />
                  {t(hint.labelKey)}
                </span>
              ))}
            </div>
          </div>
        </EmptyState>
      ) : visibleEntries.length === 0 ? (
        <EmptyState icon={Search} className="border-y border-line py-16">
          {emptyMessage}
        </EmptyState>
      ) : (
        <ListGroup>
          {visibleEntries.map(({ policy, rank, index }) => {
            const pDiags = diagsByPolicyId.get(policy.id) ?? [];
            const summary = summaryById.get(policy.id);
            const hasError = pDiags.some((d) => d.severity === "error");
            const hasDisabledRef = pDiags.some((d) => d.code === "policy-disabled-referenced");
            const shadowedBindings =
              summary?.shadowedBindings ?? localShadowing.shadowedByPolicyId.get(policy.id) ?? [];
            const fullyShadowed =
              summary?.fullyShadowed ?? localShadowing.fullyShadowedIds.has(policy.id);
            const isUnused =
              !fullyShadowed && !hasDisabledRef && pDiags.some((d) => d.code === "policy-unused");
            const firstShadowOwner = shadowedBindings[0]?.shadowedByPolicyName;

            return (
              <ListRow
                key={policy.id}
                interactive={!applying}
                onClick={() => {
                  if (!applying) onEditPolicy(policy.id);
                }}
                className={!policy.enabled ? "opacity-65" : undefined}
              >
                <div className="flex min-w-0 flex-1 items-center gap-3">
                  <Num className="w-6 shrink-0 text-right text-caption text-fg-muted">#{rank}</Num>
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="truncate text-body font-medium text-fg">
                        {policy.name || t("policies.list.unnamed")}
                      </span>
                      {!policy.enabled && (
                        <Badge variant="neutral">{t("policies.list.disabledBadge")}</Badge>
                      )}
                      {policy.enabled && hasError && (
                        <Badge variant="danger">{t("policies.list.errorBadge")}</Badge>
                      )}
                      {policy.enabled && !hasError && fullyShadowed && (
                        <Badge variant="warning">{t("policies.list.fullyShadowedBadge")}</Badge>
                      )}
                      {policy.enabled &&
                        !hasError &&
                        !fullyShadowed &&
                        shadowedBindings.length > 0 && (
                          <Badge variant="warning">{t("policies.list.shadowedBadge")}</Badge>
                        )}
                      {policy.enabled && !hasError && hasDisabledRef && (
                        <Badge variant="warning">{t("policies.list.disabledRefBadge")}</Badge>
                      )}
                      {policy.enabled && !hasError && isUnused && (
                        <Badge variant="neutral">{t("policies.list.unusedBadge")}</Badge>
                      )}
                    </div>
                    <p className="truncate text-caption text-fg-muted">
                      {renderPolicyBridgeSummary(policy)}
                      {policy.enabled && firstShadowOwner && (
                        <span>
                          {" · "}
                          {t("policies.list.shadowedByHint", { name: firstShadowOwner })}
                        </span>
                      )}
                    </p>
                  </div>
                </div>

                <div
                  className="flex shrink-0 items-center gap-1"
                  onClick={(e) => e.stopPropagation()}
                >
                  {!isFiltered && overrides.policies.length > 1 && (
                    <>
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        disabled={applying || index === 0}
                        aria-label={t("policies.list.moveUpAria", { name: policy.name })}
                        onClick={() => onMovePolicy(policy.id, -1)}
                      >
                        <Icon icon={ArrowUp} size="xs" />
                      </Button>
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        disabled={applying || index === overrides.policies.length - 1}
                        aria-label={t("policies.list.moveDownAria", { name: policy.name })}
                        onClick={() => onMovePolicy(policy.id, 1)}
                      >
                        <Icon icon={ArrowDown} size="xs" />
                      </Button>
                    </>
                  )}
                  <Switch
                    checked={policy.enabled}
                    disabled={applying}
                    label={t("policies.list.toggleAria", { name: policy.name })}
                    onCheckedChange={(checked) => onTogglePolicy(policy.id, checked)}
                  />
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    disabled={applying}
                    aria-label={t("policies.list.deleteAria", { name: policy.name })}
                    onClick={() => setDeleteTarget(policy)}
                  >
                    <Icon icon={Trash2} size="xs" className="text-fg-muted hover:text-danger" />
                  </Button>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    disabled={applying}
                    aria-label={t("policies.list.openDetailAria", { name: policy.name })}
                    onClick={() => onEditPolicy(policy.id)}
                  >
                    <Icon icon={ChevronRight} className="text-fg-muted" />
                  </Button>
                </div>
              </ListRow>
            );
          })}
        </ListGroup>
      )}

      <DeletePolicyDialog
        policy={deleteTarget}
        overrides={overrides}
        onCancel={() => setDeleteTarget(null)}
        onConfirm={(targetId) => {
          setDeleteTarget(null);
          onDeletePolicy(targetId);
        }}
      />
    </div>
  );
}
