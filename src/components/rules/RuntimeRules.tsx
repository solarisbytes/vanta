import { useMemo, useState } from "react";
import { ChevronRight, Power, RefreshCw } from "lucide-react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import {
  alignRuntimeRules,
  isRuleSet,
  targetVariant,
  type RuntimeRuleSource,
} from "@/lib/ruleRuntime";
import { cn } from "@/lib/cn";
import { formatClockTime, formatRelativeTime } from "@/lib/format";
import {
  Badge,
  Button,
  EmptyState,
  Icon,
  InlineAlert,
  LIST_GRID_ROW_CLASS,
  ListHeaderRow,
  Num,
  SearchInput,
  Select,
  TextButton,
  ToggleChip,
  Toolbar,
  ToolbarGroup,
  VirtualList,
} from "@/components/ui";
import type { ProxyMode, RuleItem, RuleProviderSummary } from "@/types/vanta";
import { RuleProviderDrawer } from "./RuleProviderDrawer";
import { RuleToolbar } from "./RuleToolbar";
import type { RuntimeRulesState, WorkspaceState } from "./useRulesData";

const GRID_COLS = "grid-cols-[2rem_5.25rem_minmax(0,1fr)_7.5rem] gap-3 px-3";

const SOURCE_LABEL_KEY: Record<
  RuntimeRuleSource,
  | "rules.runtime.sources.custom"
  | "rules.runtime.sources.profile"
  | "rules.runtime.sources.implicit"
  | "rules.runtime.sources.guard"
  | "rules.runtime.sources.remote"
  | "rules.runtime.sources.unknown"
> = {
  custom: "rules.runtime.sources.custom",
  profile: "rules.runtime.sources.profile",
  implicit: "rules.runtime.sources.implicit",
  guard: "rules.runtime.sources.guard",
  remote: "rules.runtime.sources.remote",
  unknown: "rules.runtime.sources.unknown",
};

type RuntimeSortBy = "order" | "hits";

interface RuntimeHitStats {
  hasHitMetrics: boolean;
  totalHits: number;
  matchedRuleCount: number;
  matchFallbackHits: number;
  matchSharePercent: number;
}

function isMatchFallbackRule(type: string): boolean {
  const normalized = type
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]/g, "");
  return normalized === "match" || normalized === "final";
}

function providerSummary(
  t: TFunction,
  provider: RuleProviderSummary | undefined,
  providerUnavailable: boolean
): string {
  if (providerUnavailable) return t("rules.runtime.providerStatus.unavailable");
  if (!provider) return t("rules.runtime.providerStatus.notFound");
  if (!provider.updatedAt) {
    return provider.ruleCount > 0
      ? t("rules.runtime.providerStatus.count", {
          count: provider.ruleCount,
          formatted: provider.ruleCount.toLocaleString(),
        })
      : t("rules.common.notLoaded");
  }
  return t("rules.runtime.providerStatus.countUpdated", {
    count: provider.ruleCount,
    formatted: provider.ruleCount.toLocaleString(),
    time: formatRelativeTime(provider.updatedAt),
  });
}

function formatRuntimeSummary(
  t: TFunction,
  runtime: RuntimeRulesState,
  workspaceReady: boolean,
  converged: boolean,
  mode: ProxyMode
): string | null {
  if (runtime.loading) return t("rules.runtime.summary.loading");
  if (runtime.fetchedAt === null || runtime.error) return null;

  let statusPart: string | null = null;
  if (workspaceReady && converged) {
    statusPart =
      mode === "rule" ? t("rules.runtime.summary.applied") : t("rules.runtime.summary.loaded");
  }

  return [
    statusPart,
    t("rules.runtime.summary.count", { count: runtime.rules.length }),
    t("rules.runtime.summary.fetchedAt", {
      time: formatClockTime(new Date(runtime.fetchedAt)),
    }),
  ]
    .filter(Boolean)
    .join(" · ");
}

export function RuntimeRules({
  workspace,
  runtime,
  coreRunning,
  mode,
  onRefresh,
  onOpenMisroute,
}: {
  workspace: WorkspaceState;
  runtime: RuntimeRulesState;
  coreRunning: boolean;
  mode: ProxyMode;
  onRefresh: () => void;
  onOpenMisroute?: () => void;
}) {
  const { t } = useTranslation();
  const [query, setQuery] = useState("");
  const [sourceFilter, setSourceFilter] = useState<"all" | RuntimeRuleSource>("all");
  const [sortBy, setSortBy] = useState<RuntimeSortBy>("order");
  const [matchedOnly, setMatchedOnly] = useState(false);
  const [providerName, setProviderName] = useState<string | null>(null);

  const workspaceError = workspace.error ?? workspace.data?.expectedRulesError ?? null;
  const workspaceReady = Boolean(workspace.data) && !workspace.loading && !workspaceError;
  const alignment = useMemo(
    () => alignRuntimeRules(workspace.data?.expectedRules ?? [], runtime.rules),
    [workspace.data, runtime.rules]
  );
  const summary = formatRuntimeSummary(t, runtime, workspaceReady, alignment.converged, mode);

  const takenOverRules = useMemo(() => {
    const byRuleId = new Map<string, string>();
    for (const rule of workspace.data?.expectedRules ?? []) {
      if (rule.rewrittenFrom) byRuleId.set(rule.id, rule.rewrittenFrom);
    }
    return byRuleId;
  }, [workspace.data]);

  const hitStats = useMemo<RuntimeHitStats>(() => {
    let hasHitMetrics = false;
    let totalHits = 0;
    let matchedRuleCount = 0;
    let matchFallbackHits = 0;

    for (const row of alignment.rows) {
      const hitCount = row.runtime.extra?.hitCount;
      if (hitCount === undefined) continue;
      hasHitMetrics = true;
      totalHits += hitCount;
      if (hitCount > 0) matchedRuleCount += 1;
      if (isMatchFallbackRule(row.runtime.type)) {
        matchFallbackHits += hitCount;
      }
    }

    const matchSharePercent = totalHits > 0 ? Math.round((matchFallbackHits / totalHits) * 100) : 0;

    return {
      hasHitMetrics,
      totalHits,
      matchedRuleCount,
      matchFallbackHits,
      matchSharePercent,
    };
  }, [alignment.rows]);

  const hitStatsVisible =
    coreRunning && !runtime.error && runtime.fetchedAt !== null && hitStats.hasHitMetrics;
  const effectiveMatchedOnly = hitStatsVisible && matchedOnly;
  const effectiveSortBy: RuntimeSortBy = hitStatsVisible ? sortBy : "order";

  const normalizedQuery = query.trim().toLowerCase();
  const visibleRows = useMemo(() => {
    const filtered = alignment.rows
      .map((row, index) => ({ ...row, runtimeIndex: index }))
      .filter((row) => {
        if (sourceFilter !== "all" && row.source !== sourceFilter) return false;
        if (effectiveMatchedOnly && (row.runtime.extra?.hitCount ?? 0) <= 0) return false;
        if (!normalizedQuery) return true;
        const takenOverFrom = row.planRuleId ? (takenOverRules.get(row.planRuleId) ?? "") : "";
        return [row.runtime.type, row.runtime.payload, row.runtime.proxy, takenOverFrom]
          .join(" ")
          .toLowerCase()
          .includes(normalizedQuery);
      });

    if (effectiveSortBy === "hits") {
      filtered.sort((a, b) => {
        const diff = (b.runtime.extra?.hitCount ?? 0) - (a.runtime.extra?.hitCount ?? 0);
        return diff !== 0 ? diff : a.runtimeIndex - b.runtimeIndex;
      });
    }

    return filtered;
  }, [
    alignment.rows,
    sourceFilter,
    effectiveMatchedOnly,
    normalizedQuery,
    takenOverRules,
    effectiveSortBy,
  ]);

  const providers = useMemo(
    () => new Map(runtime.providers.map((provider) => [provider.name, provider])),
    [runtime.providers]
  );
  const selectedProvider = providerName ? providers.get(providerName) : undefined;
  const providerUnavailable = Boolean(runtime.providerError);

  function renderRuntimeContent() {
    if (!coreRunning) {
      return (
        <EmptyState icon={Power} className="min-h-0 flex-1">
          <p className="text-xs font-medium text-fg">{t("rules.runtime.coreStopped.title")}</p>
          <p className="mt-1 text-caption text-fg-muted">
            {t("rules.runtime.coreStopped.description")}
          </p>
        </EmptyState>
      );
    }
    if (runtime.error) {
      return <EmptyState className="min-h-0 flex-1">{t("rules.runtime.retryHint")}</EmptyState>;
    }
    if (runtime.loading && runtime.fetchedAt === null) {
      return <EmptyState className="min-h-0 flex-1">{t("rules.runtime.loading")}</EmptyState>;
    }
    if (runtime.fetchedAt === null) {
      return <EmptyState className="min-h-0 flex-1">{t("rules.runtime.preparing")}</EmptyState>;
    }

    return (
      <div className="flex min-h-0 flex-1 flex-col">
        {hitStatsVisible && (
          <section
            aria-label={t("rules.runtime.stats.ariaLabel")}
            className="border-y border-line py-2 text-caption text-fg-secondary"
          >
            <Toolbar>
              <ToolbarGroup className="gap-x-4 gap-y-1">
                <span className="inline-flex items-center gap-1.5">
                  <span className="text-fg-muted">{t("rules.runtime.stats.totalHits")}</span>
                  <Num className="font-medium text-fg">{hitStats.totalHits.toLocaleString()}</Num>
                </span>
                <span className="inline-flex items-center gap-1.5">
                  <span className="text-fg-muted">{t("rules.runtime.stats.matchedRules")}</span>
                  <Num className="font-medium text-fg">
                    {hitStats.matchedRuleCount.toLocaleString()} /{" "}
                    {runtime.rules.length.toLocaleString()}
                  </Num>
                </span>
                <span className="inline-flex items-center gap-1.5">
                  <span className="text-fg-muted">{t("rules.runtime.stats.matchFallback")}</span>
                  <Num className="font-medium text-fg">
                    {hitStats.matchFallbackHits.toLocaleString()} ({hitStats.matchSharePercent}%)
                  </Num>
                </span>
              </ToolbarGroup>
              {hitStats.matchFallbackHits > 0 && onOpenMisroute && (
                <Button size="xs" variant="ghost" onClick={onOpenMisroute}>
                  {t("rules.runtime.stats.checkMisroute")}
                </Button>
              )}
            </Toolbar>
          </section>
        )}
        <ListHeaderRow className={GRID_COLS} aria-hidden="true">
          <span className="text-center">#</span>
          <span className="text-center">{t("rules.columns.source")}</span>
          <span className="text-left">{t("rules.columns.rule")}</span>
          <span className="text-right">{t("rules.columns.target")}</span>
        </ListHeaderRow>
        <VirtualList
          items={visibleRows}
          estimateSize={46}
          overscan={12}
          className="min-h-0 flex-1 overflow-y-auto"
          rowClassName={cn(LIST_GRID_ROW_CLASS, GRID_COLS)}
          empty={
            <EmptyState className="px-3">
              {runtime.rules.length === 0
                ? t("rules.runtime.empty.noRules")
                : t("rules.runtime.empty.noMatch")}
            </EmptyState>
          }
          renderItem={(row) => {
            const rule: RuleItem = row.runtime;
            const ruleSet = isRuleSet(rule);
            const provider = providers.get(rule.payload);
            const takenOverFrom = row.planRuleId ? takenOverRules.get(row.planRuleId) : undefined;
            const takenOverBadge = takenOverFrom ? (
              <Badge variant="accent" title={takenOverFrom} className="max-w-28 shrink-0 truncate">
                {t("rules.runtime.takenOver")}
              </Badge>
            ) : null;
            const hitCountLabel =
              rule.extra?.hitCount !== undefined ? (
                <Num className="shrink-0 text-caption text-fg-muted">
                  {t("rules.runtime.hitCount", {
                    formatted: rule.extra.hitCount.toLocaleString(),
                  })}
                </Num>
              ) : null;

            return (
              <>
                <Num className="text-center text-caption text-fg-muted">{row.runtimeIndex + 1}</Num>
                <span
                  className={
                    row.source === "unknown"
                      ? "text-center text-caption text-warning"
                      : "text-center text-caption text-fg-secondary"
                  }
                >
                  {t(SOURCE_LABEL_KEY[row.source])}
                </span>
                {ruleSet ? (
                  <TextButton
                    onClick={() => setProviderName(rule.payload)}
                    aria-label={t("rules.runtime.viewProviderAria", { name: rule.payload })}
                    className="flex min-w-0 flex-col items-start justify-center gap-0.5"
                  >
                    <span className="flex min-w-0 max-w-full items-center gap-1.5">
                      <Icon icon={ChevronRight} className="shrink-0 text-fg-muted" />
                      {takenOverBadge}
                      <Badge variant="neutral" mono className="shrink-0 text-fg-secondary">
                        {rule.type}
                      </Badge>
                      <Num className="truncate font-medium text-fg hover:text-accent">
                        {rule.payload || "—"}
                      </Num>
                      {hitCountLabel}
                    </span>
                    <span className="max-w-full truncate pl-5 text-caption text-fg-muted">
                      {providerSummary(t, provider, providerUnavailable)}
                    </span>
                  </TextButton>
                ) : (
                  <div className="flex min-w-0 items-center gap-2">
                    {takenOverBadge}
                    <Badge variant="neutral" mono className="max-w-36 shrink-0 truncate">
                      {rule.type}
                    </Badge>
                    <Num className="truncate font-medium text-fg">{rule.payload || "—"}</Num>
                    {hitCountLabel}
                  </div>
                )}
                <Badge
                  variant={targetVariant(rule.proxy)}
                  title={rule.proxy}
                  className="w-fit max-w-full shrink-0 truncate justify-self-end"
                >
                  {rule.proxy || "—"}
                </Badge>
              </>
            );
          }}
        />
      </div>
    );
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <RuleToolbar>
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <h2 className="text-xs font-semibold text-fg">{t("rules.runtime.title")}</h2>
          {summary && <Num className="text-caption text-fg-muted">{summary}</Num>}
        </div>
        <ToolbarGroup>
          <SearchInput
            value={query}
            onChange={setQuery}
            ariaLabel={t("rules.runtime.searchAriaLabel")}
            placeholder={t("rules.runtime.searchPlaceholder")}
            className="w-64"
          />
          <Select
            aria-label={t("rules.runtime.filterAriaLabel")}
            value={sourceFilter}
            onChange={(event) => setSourceFilter(event.target.value as "all" | RuntimeRuleSource)}
            className="w-auto shrink-0"
          >
            <option value="all">{t("rules.runtime.filter.all")}</option>
            <option value="custom">{t(SOURCE_LABEL_KEY.custom)}</option>
            <option value="profile">{t(SOURCE_LABEL_KEY.profile)}</option>
            <option value="implicit">{t(SOURCE_LABEL_KEY.implicit)}</option>
            <option value="unknown">{t(SOURCE_LABEL_KEY.unknown)}</option>
          </Select>
          {hitStatsVisible && (
            <>
              <Select
                aria-label={t("rules.runtime.sortAriaLabel")}
                value={sortBy}
                onChange={(event) => setSortBy(event.target.value as RuntimeSortBy)}
                className="w-auto shrink-0"
              >
                <option value="order">{t("rules.runtime.sort.order")}</option>
                <option value="hits">{t("rules.runtime.sort.hits")}</option>
              </Select>
              <ToggleChip
                active={matchedOnly}
                onClick={() => setMatchedOnly((current) => !current)}
                className="shrink-0"
              >
                {t("rules.runtime.filter.matchedOnly")}
              </ToggleChip>
            </>
          )}
          <Button
            size="icon-md"
            variant="secondary"
            aria-label={t("rules.runtime.refreshAriaLabel")}
            title={t("rules.runtime.refreshTitle")}
            disabled={!coreRunning || runtime.loading}
            onClick={onRefresh}
          >
            <Icon icon={RefreshCw} className={cn(runtime.loading && "animate-spin")} />
          </Button>
        </ToolbarGroup>
      </RuleToolbar>

      {coreRunning && mode !== "rule" && (
        <InlineAlert variant="warning">
          {t("rules.runtime.modeWarning", {
            mode:
              mode === "global" ? t("rules.runtime.modes.global") : t("rules.runtime.modes.direct"),
          })}
        </InlineAlert>
      )}

      {runtime.error && (
        <InlineAlert>{t("rules.runtime.errors.runtime", { error: runtime.error })}</InlineAlert>
      )}

      {runtime.providerError && !runtime.error && (
        <InlineAlert variant="warning">
          {t("rules.runtime.errors.provider", { error: runtime.providerError })}
        </InlineAlert>
      )}

      {workspaceError && !runtime.error && (
        <InlineAlert variant="warning">
          {t("rules.runtime.errors.workspace", { error: workspaceError })}
        </InlineAlert>
      )}

      {runtime.fetchedAt !== null &&
        !runtime.error &&
        workspaceReady &&
        mismatchNotice(t, alignment, workspace)}

      {renderRuntimeContent()}

      <RuleProviderDrawer
        name={providerName}
        provider={selectedProvider}
        providerUnavailable={providerUnavailable}
        fetchedAt={runtime.providerFetchedAt}
        onUpdated={onRefresh}
        onClose={() => setProviderName(null)}
      />
    </div>
  );
}

function mismatchNotice(
  t: TFunction,
  alignment: ReturnType<typeof alignRuntimeRules>,
  workspace: WorkspaceState
) {
  if (!workspace.data || (alignment.unknown === 0 && alignment.missing === 0)) return null;
  const differences = [
    alignment.unknown > 0
      ? t("rules.runtime.mismatch.unknown", { count: alignment.unknown })
      : null,
    alignment.missing > 0
      ? t("rules.runtime.mismatch.missing", { count: alignment.missing })
      : null,
  ]
    .filter(Boolean)
    .join(t("rules.runtime.mismatch.separator"));
  return (
    <InlineAlert
      variant="warning"
      className="text-caption leading-relaxed"
      title={t("rules.runtime.mismatch.title")}
    >
      {t("rules.runtime.mismatch.body", { differences })}
    </InlineAlert>
  );
}
