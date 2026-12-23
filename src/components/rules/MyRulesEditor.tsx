import { useEffect, useMemo, useState } from "react";
import { ArrowDown, ArrowUp, ChevronRight, ExternalLink, Pencil, Plus, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  EmptyState,
  Icon,
  Num,
  SearchInput,
  Switch,
  TextButton,
  ToolbarGroup,
} from "@/components/ui";
import { cn } from "@/lib/cn";
import { createRuleId, type PolicyDraftCommand } from "@/lib/policyDraft";
import { orderRulesByEffectivePriority } from "@/lib/policyModel";
import { ruleTargetLabel, type RuleDraftInput } from "@/lib/ruleMatching";
import { resolveCompiledTargetName } from "@/lib/ruleRuntime";
import type { LocalizedDiagnostic, Policy, PolicyTopology, Rule } from "@/types/vanta";
import { AddRuleDialog } from "./AddRuleDialog";
import { RuleTestDialog } from "./RuleTestDialog";
import { RuleToolbar } from "./RuleToolbar";

interface MyRulesEditorProps {
  activeProfileId: string;
  draftRules: Rule[];
  policies: readonly Policy[];
  topology: PolicyTopology | null;
  diagnostics: readonly LocalizedDiagnostic[];
  onDispatch: (cmd: PolicyDraftCommand) => void;
  onOpenPolicy: (policyId: string) => void;
  profileRuleCount: number | null;
  profileRuleError: boolean;
  onOpenProfileRules: () => void;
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
  profileRuleCount,
  profileRuleError,
  onOpenProfileRules,
  onOpenTemplates,
  onOpenApps,
  onOpenMisroute,
  uncoveredMisrouteCount = 0,
}: MyRulesEditorProps) {
  const { t } = useTranslation();
  const [addOpen, setAddOpen] = useState(false);
  const [testOpen, setTestOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [editingRule, setEditingRule] = useState<Rule | null>(null);

  useEffect(() => {
    setEditingRule(null);
    setAddOpen(false);
    setTestOpen(false);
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

  let profileRuleSummary: string;
  if (profileRuleError) {
    profileRuleSummary = t("rules.myRules.profile.error");
  } else if (profileRuleCount === null) {
    profileRuleSummary = t("rules.myRules.profile.loading");
  } else {
    profileRuleSummary = t("rules.myRules.profile.count", { count: profileRuleCount });
  }

  return (
    <div className="flex flex-col gap-3">
      <RuleToolbar>
        <div className="flex items-center gap-2">
          <h2 className="text-xs font-semibold text-fg">{t("rules.myRules.title")}</h2>
          <Badge variant="neutral" mono>
            {draftRules.length}
          </Badge>
          <span className="text-caption text-fg-muted">{t("rules.myRules.beforeProfile")}</span>
        </div>
        <ToolbarGroup>
          {onOpenTemplates && (
            <Button size="sm" variant="secondary" onClick={onOpenTemplates}>
              {t("rules.myRules.templates")}
            </Button>
          )}
          {onOpenApps && (
            <Button size="sm" variant="secondary" onClick={onOpenApps}>
              {t("rules.myRules.appSplit")}
            </Button>
          )}
          {onOpenMisroute && (
            <Button size="sm" variant="ghost" onClick={onOpenMisroute}>
              {t("rules.myRules.misroute")}
              {uncoveredMisrouteCount > 0 && (
                <Badge variant="warning" mono>
                  {uncoveredMisrouteCount}
                </Badge>
              )}
            </Button>
          )}
          <Button size="sm" variant="secondary" onClick={() => setTestOpen(true)}>
            {t("rules.test.open")}
          </Button>
          <Button size="sm" variant="primary" onClick={() => setAddOpen(true)}>
            <Icon icon={Plus} />
            {t("rules.myRules.add")}
          </Button>
        </ToolbarGroup>
      </RuleToolbar>

      {(draftRules.length >= 8 || query.trim().length > 0) && (
        <SearchInput
          value={query}
          onChange={setQuery}
          ariaLabel={t("rules.myRules.searchAriaLabel")}
          placeholder={t("rules.myRules.searchPlaceholder")}
          className="w-64"
        />
      )}

      <section className="border-b border-line">
        {visibleRules.length === 0 ? (
          <EmptyState className="px-3">
            {draftRules.length === 0 ? t("rules.myRules.empty") : t("rules.myRules.noMatch")}
          </EmptyState>
        ) : (
          <div className="max-h-[55vh] divide-y divide-line overflow-y-auto">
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
                <div
                  key={rule.id}
                  className={cn(
                    "flex items-center justify-between gap-2.5 py-2.5 text-xs transition-colors hover:bg-subtle/40",
                    !rule.enabled && "opacity-55"
                  )}
                >
                  <div className="flex min-w-0 flex-1 items-center gap-2.5">
                    <Num className="w-6 shrink-0 text-right text-caption text-fg-muted">
                      {realIndex + 1}
                    </Num>
                    <Switch
                      checked={rule.enabled}
                      label={t("rules.myRules.toggleLabel")}
                      onCheckedChange={(enabled) =>
                        onDispatch({ type: "toggleRule", id: rule.id, enabled })
                      }
                    />
                    <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                      {isPolicyOwned ? (
                        <Num className="truncate text-fg">
                          {rule.condition}
                          {(rule.modifiers ?? []).length > 0 && (
                            <span className="text-fg-muted">
                              {" "}
                              · {(rule.modifiers ?? []).join(",")}
                            </span>
                          )}
                        </Num>
                      ) : (
                        <TextButton
                          onClick={() => setEditingRule(rule)}
                          title={t("rules.myRules.editLineTitle")}
                          mono
                          className="truncate text-fg hover:text-accent"
                        >
                          {rule.condition}
                          {(rule.modifiers ?? []).length > 0 && (
                            <span className="text-fg-muted">
                              {" "}
                              · {(rule.modifiers ?? []).join(",")}
                            </span>
                          )}
                        </TextButton>
                      )}
                      <div className="flex min-w-0 flex-wrap items-center gap-1.5 text-caption text-fg-muted">
                        {isPolicyOwned ? (
                          <Badge variant="neutral">{targetLabel}</Badge>
                        ) : (
                          <Num className="truncate">→ {targetLabel}</Num>
                        )}
                        {rule.note?.trim() && (
                          <span className="truncate text-fg-muted">· {rule.note}</span>
                        )}
                      </div>
                      {rDiags.map((diag, idx) => (
                        <span
                          key={`${diag.code}-${idx}`}
                          className={
                            diag.severity === "error"
                              ? "truncate text-caption text-danger"
                              : "truncate text-caption text-warning"
                          }
                        >
                          {diag.message}
                        </span>
                      ))}
                    </div>
                  </div>

                  <div className="flex shrink-0 items-center gap-0.5">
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
                </div>
              );
            })}
          </div>
        )}
      </section>

      {activeProfileId && (
        <div className="flex items-center justify-between gap-2 text-caption text-fg-muted">
          <span>{profileRuleSummary}</span>
          <Button size="sm" variant="ghost" onClick={onOpenProfileRules}>
            {t("rules.myRules.profile.view")}
            <Icon icon={ChevronRight} />
          </Button>
        </div>
      )}

      <RuleTestDialog open={testOpen} draftRules={draftRules} onClose={() => setTestOpen(false)} />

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
