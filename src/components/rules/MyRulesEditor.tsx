import { useEffect, useMemo, useState } from "react";
import { ArrowDown, ArrowUp, ExternalLink, ListPlus, Pencil, Plus, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  EmptyState,
  Icon,
  LIST_GRID_ROW_CLASS,
  ListHeaderRow,
  Num,
  SearchInput,
  Switch,
  TextButton,
  Toolbar,
  ToolbarGroup,
} from "@/components/ui";
import { cn } from "@/lib/cn";
import { createRuleId, type PolicyDraftCommand } from "@/lib/policyDraft";
import { orderRulesByEffectivePriority } from "@/lib/policyModel";
import { ruleTargetLabel, type RuleDraftInput } from "@/lib/ruleMatching";
import { resolveCompiledTargetName, targetVariant } from "@/lib/ruleRuntime";
import type { LocalizedDiagnostic, Policy, PolicyTopology, Rule } from "@/types/vanta";
import { AddRuleDialog } from "./AddRuleDialog";
import { RULE_GRID_WITH_ACTIONS_COLS } from "./ruleGrid";

interface MyRulesEditorProps {
  activeProfileId: string;
  draftRules: Rule[];
  policies: readonly Policy[];
  topology: PolicyTopology | null;
  diagnostics: readonly LocalizedDiagnostic[];
  onDispatch: (cmd: PolicyDraftCommand) => void;
  onOpenPolicy: (policyId: string) => void;
  onOpenTemplates?: () => void;
  onOpenApps?: () => void;
  onOpenMisroute?: () => void;
  uncoveredMisrouteCount?: number;
}

export function MyRulesEditor({
  activeProfileId,
  draftRules,
  policies,
  topology,
  diagnostics,
  onDispatch,
  onOpenPolicy,
  onOpenTemplates,
  onOpenApps,
  onOpenMisroute,
  uncoveredMisrouteCount = 0,
}: MyRulesEditorProps) {
  const { t } = useTranslation();
  const [addOpen, setAddOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [editingRule, setEditingRule] = useState<Rule | null>(null);

  useEffect(() => {
    setEditingRule(null);
    setAddOpen(false);
    setQuery("");
  }, [activeProfileId]);

  const orderedRules = useMemo(
    () => orderRulesByEffectivePriority(draftRules, policies),
    [draftRules, policies]
  );

  const ruleBoundaryKey = (rule: Rule): string =>
    rule.target.kind === "policy" ? `policy:${rule.target.id}` : "independent";

  const { boundarySiblings, siblingPositionById } = useMemo(() => {
    const groups = new Map<string, string[]>();
    for (const rule of orderedRules) {
      const key = ruleBoundaryKey(rule);
      const list = groups.get(key) ?? [];
      list.push(rule.id);
      groups.set(key, list);
    }
    const positions = new Map<string, { pos: number; total: number }>();
    for (const list of groups.values()) {
      const total = list.length;
      for (let i = 0; i < total; i++) {
        positions.set(list[i], { pos: i, total });
      }
    }
    return { boundarySiblings: groups, siblingPositionById: positions };
  }, [orderedRules]);

  const moveWithinBoundary = (rule: Rule, delta: -1 | 1) => {
    const siblings = boundarySiblings.get(ruleBoundaryKey(rule)) ?? [];
    const pos = siblings.indexOf(rule.id);
    const targetId = siblings[pos + delta];
    if (pos < 0 || !targetId) return;
    const fromIdx = draftRules.findIndex((r) => r.id === rule.id);
    const toIdx = draftRules.findIndex((r) => r.id === targetId);
    if (fromIdx < 0 || toIdx < 0) return;
    const next = [...draftRules];
    const [moved] = next.splice(fromIdx, 1);
    next.splice(toIdx, 0, moved);
    onDispatch({ type: "reorderRules", rules: next });
  };

  const indexById = useMemo(
    () => new Map(orderedRules.map((item, idx) => [item.id, idx])),
    [orderedRules]
  );

  const ruleDiagsById = useMemo(() => {
    const map = new Map<string, LocalizedDiagnostic[]>();
    for (const d of diagnostics) {
      if (d.owner.kind !== "rule") continue;
      const list = map.get(d.owner.id) ?? [];
      list.push(d);
      map.set(d.owner.id, list);
    }
    return map;
  }, [diagnostics]);

  const normalizedQuery = query.trim().toLowerCase();
  const isFiltered = normalizedQuery.length > 0;
  const visibleRules = useMemo(() => {
    if (!normalizedQuery) return orderedRules;
    return orderedRules.filter((rule) =>
      `${rule.condition} ${ruleTargetLabel(rule.target, topology, policies)} ${rule.note ?? ""}`
        .toLowerCase()
        .includes(normalizedQuery)
    );
  }, [orderedRules, normalizedQuery, topology, policies]);

  const handleAdd = (draft: RuleDraftInput, note: string, replaceId?: string) => {
    if (replaceId) {
      onDispatch({
        type: "updateRule",
        id: replaceId,
        patch: {
          condition: draft.condition,
          target: draft.target,
          modifiers: draft.modifiers,
          note: note.trim() || undefined,
        },
      });
    } else {
      onDispatch({
        type: "addRule",
        rule: {
          id: createRuleId(),
          condition: draft.condition,
          target: draft.target,
          modifiers: draft.modifiers,
          enabled: true,
          ...(note.trim() ? { note: note.trim() } : {}),
        },
        prepend: false,
      });
    }
    setQuery("");
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <Toolbar>
        <ToolbarGroup>
          {(draftRules.length > 0 || query.trim().length > 0) && (
            <SearchInput
              value={query}
              onChange={setQuery}
              ariaLabel={t("rules.myRules.searchAriaLabel")}
              placeholder={t("rules.myRules.searchPlaceholder")}
              className="w-60"
            />
          )}
        </ToolbarGroup>
        <ToolbarGroup>
          {onOpenTemplates && (
            <Button size="sm" variant="ghost" onClick={onOpenTemplates}>
              {t("rules.myRules.templates")}
            </Button>
          )}
          {onOpenApps && (
            <Button size="sm" variant="ghost" onClick={onOpenApps}>
              {t("rules.myRules.appSplit")}
            </Button>
          )}
          {onOpenMisroute && uncoveredMisrouteCount > 0 && (
            <Button size="sm" variant="ghost" onClick={onOpenMisroute}>
              {t("rules.myRules.misroute")}
              <Badge variant="warning" mono>
                {uncoveredMisrouteCount}
              </Badge>
            </Button>
          )}
          <Button size="sm" variant="primary" onClick={() => setAddOpen(true)}>
            <Icon icon={Plus} />
            {t("rules.myRules.add")}
          </Button>
        </ToolbarGroup>
      </Toolbar>

      <div className="flex min-h-0 flex-1 flex-col">
        {visibleRules.length === 0 ? (
          <EmptyState
            icon={ListPlus}
            className="min-h-0 flex-1 px-3"
            action={
              onOpenTemplates ? (
                <TextButton tone="accent" onClick={onOpenTemplates}>
                  {t("rules.myRules.emptyTemplates")} →
                </TextButton>
              ) : undefined
            }
          >
            {draftRules.length === 0 ? (
              <>
                <p className="text-xs font-medium text-fg">{t("rules.myRules.emptyTitle")}</p>
                <p className="mt-1 text-caption text-fg-muted">{t("rules.myRules.emptyHint")}</p>
              </>
            ) : (
              t("rules.myRules.noMatch")
            )}
          </EmptyState>
        ) : (
          <>
            <ListHeaderRow
              className={cn(RULE_GRID_WITH_ACTIONS_COLS, "min-h-8")}
              aria-hidden="true"
            >
              <span className="text-center">#</span>
              <span />
              <span className="text-left">{t("rules.columns.rule")}</span>
              <span className="text-right">{t("rules.columns.target")}</span>
              <span />
            </ListHeaderRow>
            <ol className="min-h-0 flex-1 overflow-y-auto">
              {visibleRules.map((rule) => {
                const realIndex = indexById.get(rule.id) ?? -1;
                const isPolicyOwned = rule.target.kind === "policy";
                const resolvedTarget = resolveCompiledTargetName(rule.target, topology, policies);
                const targetLabel =
                  resolvedTarget || ruleTargetLabel(rule.target, topology, policies);
                const rDiags = ruleDiagsById.get(rule.id) ?? [];
                const siblingInfo = siblingPositionById.get(rule.id);
                const siblingPos = siblingInfo?.pos ?? -1;
                const siblingTotal = siblingInfo?.total ?? 0;

                return (
                  <li
                    key={rule.id}
                    className={cn(
                      LIST_GRID_ROW_CLASS,
                      RULE_GRID_WITH_ACTIONS_COLS,
                      "min-h-11 py-1.5",
                      !rule.enabled && "opacity-55"
                    )}
                  >
                    <Num className="text-center text-caption text-fg-muted">{realIndex + 1}</Num>
                    <div className="flex justify-center">
                      <Switch
                        checked={rule.enabled}
                        label={t("rules.myRules.toggleLabel")}
                        onCheckedChange={(enabled) =>
                          onDispatch({ type: "toggleRule", id: rule.id, enabled })
                        }
                      />
                    </div>
                    <div className="flex min-w-0 flex-col gap-0.5">
                      {isPolicyOwned ? (
                        <Num className="truncate text-fg">{rule.condition}</Num>
                      ) : (
                        <TextButton
                          onClick={() => setEditingRule(rule)}
                          title={t("rules.myRules.editLineTitle")}
                          mono
                          className="truncate text-fg hover:text-accent"
                        >
                          {rule.condition}
                        </TextButton>
                      )}
                      {(rule.modifiers ?? []).length > 0 && (
                        <Num className="truncate text-caption text-fg-muted">
                          {(rule.modifiers ?? []).join(",")}
                        </Num>
                      )}
                      {(rule.note?.trim() || rDiags.length > 0) && (
                        <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5">
                          {rule.note?.trim() && (
                            <span className="max-w-full truncate text-caption text-fg-muted">
                              {rule.note}
                            </span>
                          )}
                          {rDiags.map((diag, idx) => (
                            <span
                              key={`${diag.code}-${idx}`}
                              className={cn(
                                "max-w-full truncate text-caption",
                                diag.severity === "error" ? "text-danger" : "text-warning"
                              )}
                            >
                              {diag.message}
                            </span>
                          ))}
                        </div>
                      )}
                    </div>
                    <div className="flex min-w-0 justify-end">
                      <Badge
                        variant={targetVariant(targetLabel)}
                        title={targetLabel}
                        className="max-w-full shrink-0 truncate"
                      >
                        {targetLabel}
                      </Badge>
                    </div>
                    <div className="flex items-center justify-end gap-0.5">
                      <Button
                        size="icon"
                        variant="ghost"
                        aria-label={t("rules.myRules.moveUp")}
                        disabled={isFiltered || siblingPos <= 0}
                        onClick={() => moveWithinBoundary(rule, -1)}
                      >
                        <Icon icon={ArrowUp} />
                      </Button>
                      <Button
                        size="icon"
                        variant="ghost"
                        aria-label={t("rules.myRules.moveDown")}
                        disabled={isFiltered || siblingPos < 0 || siblingPos >= siblingTotal - 1}
                        onClick={() => moveWithinBoundary(rule, 1)}
                      >
                        <Icon icon={ArrowDown} />
                      </Button>
                      {isPolicyOwned && rule.target.kind === "policy" ? (
                        <Button
                          size="xs"
                          variant="ghost"
                          onClick={() => {
                            if (rule.target.kind === "policy") onOpenPolicy(rule.target.id);
                          }}
                        >
                          <Icon icon={ExternalLink} size="xs" />
                          {t("policies.rulesLink.goToPolicy")}
                        </Button>
                      ) : (
                        <>
                          <Button
                            size="icon"
                            variant="ghost"
                            aria-label={t("rules.myRules.edit")}
                            onClick={() => setEditingRule(rule)}
                          >
                            <Icon icon={Pencil} />
                          </Button>
                          <Button
                            size="icon"
                            variant="ghost"
                            aria-label={t("rules.myRules.delete")}
                            onClick={() => onDispatch({ type: "deleteRule", id: rule.id })}
                          >
                            <Icon icon={Trash2} className="text-danger" />
                          </Button>
                        </>
                      )}
                    </div>
                  </li>
                );
              })}
            </ol>
          </>
        )}
      </div>

      <AddRuleDialog
        open={addOpen || editingRule !== null}
        topology={topology}
        policies={policies}
        onClose={() => {
          setAddOpen(false);
          setEditingRule(null);
        }}
        initialRule={
          editingRule
            ? {
                id: editingRule.id,
                condition: editingRule.condition,
                target: editingRule.target,
                modifiers: editingRule.modifiers ?? [],
                note: editingRule.note ?? "",
              }
            : undefined
        }
        onAdd={handleAdd}
      />
    </div>
  );
}
