import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  EmptyState,
  LIST_GRID_ROW_CLASS,
  ListHeaderRow,
  Num,
  SearchInput,
  Select,
  VirtualList,
} from "@/components/ui";
import { describeGroupName, describeRuleLine, targetVariant } from "@/lib/ruleRuntime";
import type { PlannedRule, PolicyTopology } from "@/types/vanta";
import { RuleToolbar } from "./RuleToolbar";
import { cn } from "@/lib/cn";

const GRID_COLS = "grid-cols-[2rem_minmax(0,1fr)_7.5rem] gap-3 px-3";
const SYNTHETIC_SOURCE_KEY = "__SYNTHETIC__";

interface SourceOption {
  key: string;
  label: string;
  count: number;
}

export function SubscriptionRulesView({
  subscriptionRules,
  loading,
  error,
  topology,
  onRetry,
}: {
  subscriptionRules: PlannedRule[];
  loading: boolean;
  error: string | null;
  topology?: PolicyTopology | null;
  onRetry: () => void;
}) {
  const { t } = useTranslation();
  const [query, setQuery] = useState("");
  const [selectedSource, setSelectedSource] = useState("ALL");
  const [selectedType, setSelectedType] = useState("ALL");

  const rows = useMemo(
    () =>
      subscriptionRules.map((rule, index) => {
        const sourceId = rule.sourceProfileId?.trim();
        const sourceName = rule.sourceProfileName?.trim();
        const sourceKey = sourceId || sourceName || SYNTHETIC_SOURCE_KEY;
        return {
          ...rule,
          sourceIndex: index,
          sourceKey,
          ...describeRuleLine(rule.line),
        };
      }),
    [subscriptionRules]
  );

  const sourceOptions = useMemo<SourceOption[]>(() => {
    const counts = new Map<string, number>();
    const labelByKey = new Map<string, string>();
    for (const src of topology?.sources ?? []) {
      const key = src.profileId.trim();
      if (key) labelByKey.set(key, src.label.trim() || key);
    }
    for (const rule of rows) {
      counts.set(rule.sourceKey, (counts.get(rule.sourceKey) ?? 0) + 1);
      if (rule.sourceKey === SYNTHETIC_SOURCE_KEY) {
        labelByKey.set(rule.sourceKey, t("rules.subscription.syntheticSource"));
      } else if (!labelByKey.has(rule.sourceKey)) {
        labelByKey.set(rule.sourceKey, rule.sourceProfileName?.trim() || rule.sourceKey);
      }
    }

    const orderedKeys: string[] = [];
    const seen = new Set<string>();
    for (const src of topology?.sources ?? []) {
      const key = src.profileId.trim();
      if (key && counts.has(key) && !seen.has(key)) {
        seen.add(key);
        orderedKeys.push(key);
      }
    }
    for (const key of counts.keys()) {
      if (key !== SYNTHETIC_SOURCE_KEY && !seen.has(key)) {
        seen.add(key);
        orderedKeys.push(key);
      }
    }
    if (counts.has(SYNTHETIC_SOURCE_KEY)) {
      orderedKeys.push(SYNTHETIC_SOURCE_KEY);
    }

    return orderedKeys.map((key) => ({
      key,
      label: labelByKey.get(key) ?? key,
      count: counts.get(key) ?? 0,
    }));
  }, [rows, topology, t]);

  useEffect(() => {
    if (selectedSource !== "ALL" && !sourceOptions.some((opt) => opt.key === selectedSource)) {
      setSelectedSource("ALL");
    }
  }, [sourceOptions, selectedSource]);

  const sourceFilteredRows = useMemo(
    () =>
      selectedSource === "ALL" ? rows : rows.filter((rule) => rule.sourceKey === selectedSource),
    [rows, selectedSource]
  );

  const typeCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const rule of sourceFilteredRows) {
      counts.set(rule.type, (counts.get(rule.type) ?? 0) + 1);
    }
    return counts;
  }, [sourceFilteredRows]);

  const ruleTypes = useMemo(
    () =>
      [...typeCounts.entries()]
        .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
        .slice(0, 8)
        .map(([type]) => type),
    [typeCounts]
  );

  useEffect(() => {
    if (selectedType !== "ALL" && !ruleTypes.includes(selectedType)) {
      setSelectedType("ALL");
    }
  }, [ruleTypes, selectedType]);

  const hasMultipleSources = useMemo(
    () => sourceOptions.filter((opt) => opt.key !== SYNTHETIC_SOURCE_KEY).length > 1,
    [sourceOptions]
  );

  const normalizedQuery = query.trim().toLowerCase();
  const visibleRows = useMemo(
    () =>
      sourceFilteredRows.filter((rule) => {
        if (selectedType !== "ALL" && rule.type !== selectedType) return false;
        if (!normalizedQuery) return true;
        return `${rule.line} ${describeGroupName(rule.target, topology)} ${rule.sourceProfileName ?? ""}`
          .toLowerCase()
          .includes(normalizedQuery);
      }),
    [sourceFilteredRows, selectedType, normalizedQuery, topology]
  );

  const hasActiveFilter =
    Boolean(normalizedQuery) || selectedType !== "ALL" || selectedSource !== "ALL";

  let countSummary: string;
  if (loading && subscriptionRules.length === 0) {
    countSummary = t("rules.subscription.loading");
  } else if (hasActiveFilter) {
    countSummary = t("rules.subscription.filteredCount", {
      count: subscriptionRules.length,
      visible: visibleRows.length,
      total: subscriptionRules.length,
    });
  } else {
    countSummary = t("rules.subscription.count", { count: subscriptionRules.length });
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <RuleToolbar>
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <h2 className="text-xs font-semibold text-fg">{t("rules.subscription.title")}</h2>
          <Badge variant="neutral">{t("rules.subscription.readOnly")}</Badge>
          <Num className="text-caption text-fg-muted">{countSummary}</Num>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <SearchInput
            value={query}
            onChange={setQuery}
            ariaLabel={t("rules.subscription.searchAriaLabel")}
            placeholder={t("rules.subscription.searchPlaceholder")}
            className="w-60"
          />
          {sourceOptions.length > 0 && (
            <Select
              aria-label={t("rules.subscription.sourceFilterAriaLabel")}
              value={selectedSource}
              onChange={(event) => setSelectedSource(event.target.value)}
              className="w-auto min-w-28 max-w-48 shrink-0"
            >
              <option value="ALL">
                {t("rules.subscription.allSources", { count: subscriptionRules.length })}
              </option>
              {sourceOptions.map((opt) => (
                <option key={opt.key} value={opt.key}>
                  {opt.label} · {opt.count}
                </option>
              ))}
            </Select>
          )}
          <Select
            aria-label={t("rules.subscription.filterAriaLabel")}
            value={selectedType}
            onChange={(event) => setSelectedType(event.target.value)}
            className="w-auto min-w-28 max-w-48 shrink-0"
          >
            <option value="ALL">
              {t("rules.subscription.allTypes", { count: sourceFilteredRows.length })}
            </option>
            {ruleTypes.map((type) => (
              <option key={type} value={type}>
                {type} · {typeCounts.get(type) ?? 0}
              </option>
            ))}
          </Select>
        </div>
      </RuleToolbar>

      <div className="flex min-h-0 flex-1 flex-col">
        <ListHeaderRow className={GRID_COLS} aria-hidden="true">
          <span className="text-center">#</span>
          <span className="text-left">{t("rules.columns.rule")}</span>
          <span className="text-right">{t("rules.columns.target")}</span>
        </ListHeaderRow>

        {error ? (
          <EmptyState
            className="px-3"
            action={
              <Button size="sm" variant="secondary" onClick={onRetry}>
                {t("rules.subscription.retry")}
              </Button>
            }
          >
            {t("rules.subscription.error", { error })}
          </EmptyState>
        ) : loading && subscriptionRules.length === 0 ? (
          <EmptyState className="px-3">{t("rules.subscription.loadingRules")}</EmptyState>
        ) : visibleRows.length === 0 ? (
          <EmptyState className="px-3">
            {subscriptionRules.length === 0
              ? t("rules.subscription.empty")
              : t("rules.subscription.noMatch")}
          </EmptyState>
        ) : (
          <VirtualList
            items={visibleRows}
            estimateSize={40}
            overscan={12}
            className="min-h-0 flex-1 overflow-y-auto"
            rowClassName={cn(LIST_GRID_ROW_CLASS, GRID_COLS)}
            renderItem={(rule) => (
              <>
                <Num className="text-center text-caption text-fg-muted">{rule.sourceIndex + 1}</Num>
                <div className="flex min-w-0 items-center gap-2">
                  <Badge
                    variant="neutral"
                    mono
                    className="max-w-40 shrink-0 truncate justify-start"
                  >
                    {rule.type}
                  </Badge>
                  <Num className="truncate font-medium text-fg">{rule.payload || "—"}</Num>
                  {hasMultipleSources && rule.sourceProfileName && (
                    <Badge variant="neutral" className="max-w-28 shrink-0 truncate">
                      {rule.sourceProfileName}
                    </Badge>
                  )}
                </div>
                <span className="flex min-w-0 items-center justify-end gap-1.5">
                  {rule.rewrittenFrom && (
                    <Badge
                      variant="accent"
                      title={describeGroupName(rule.rewrittenFrom, topology)}
                      className="max-w-24 shrink-0 truncate"
                    >
                      {t("rules.subscription.takenOver")}
                    </Badge>
                  )}
                  <Badge
                    variant={targetVariant(rule.target)}
                    title={rule.target}
                    className="w-fit max-w-full shrink-0 truncate"
                  >
                    {describeGroupName(rule.target, topology) || "—"}
                  </Badge>
                </span>
              </>
            )}
          />
        )}
      </div>
    </div>
  );
}
