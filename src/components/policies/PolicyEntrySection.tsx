import { useMemo, useRef, useState } from "react";
import { Check, ChevronDown, ChevronRight, Pencil, Plus, Trash2, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  EmptyState,
  FOCUS_RING_INSET_CLASS,
  Icon,
  Num,
  SearchInput,
  SectionLabel,
  SegmentedControl,
  Switch,
  UnstyledButton,
  VirtualList,
} from "@/components/ui";
import { cn } from "@/lib/cn";
import { createRuleId } from "@/lib/policyDraft";
import {
  buildParentsByMemberMap,
  collectInheritedGroupRules,
  describeTargetLabel,
  groupTargetRefKey,
  normalizeRuleBindingKey,
  resolveProfileGroupName,
  type LocalShadowingResult,
} from "@/lib/policyModel";
import type {
  LocalizedDiagnostic,
  Policy,
  PolicyTopology,
  Rule,
  ProfileGroupRef,
  ProfileRuleBinding,
} from "@/types/vanta";
import { RuleConditionBuilder } from "./RuleConditionBuilder";

type EntryTab = "mergedGroups" | "matchedRules" | "customRules";

interface GroupOption {
  key: string;
  ref: ProfileGroupRef;
  label: string;
  resolvedName: string;
  ruleCount: number;
  rules: readonly { condition: string; modifiers: string[]; viaGroup?: string }[];
  inheritedViaGroups: readonly string[];
}

interface ExistingRuleItem {
  id: string;
  kind: "profile" | "custom";
  condition: string;
  modifiers: string[];
  originalTarget: string;
  bindingKey: string;
  ruleId?: string;
}

interface PolicyEntrySectionProps {
  policyId: string;
  policyName: string;
  activeTab?: EntryTab;
  onChangeActiveTab?: (tab: EntryTab) => void;
  mergedGroups: readonly ProfileGroupRef[];
  matchedRules: readonly ProfileRuleBinding[];
  ownedRules: readonly Rule[];
  otherCustomRules: readonly Rule[];
  allPolicies: readonly Policy[];
  topology: PolicyTopology | null;
  shadowing: LocalShadowingResult;
  diagnostics: readonly LocalizedDiagnostic[];
  onChangeMergedGroups: (next: ProfileGroupRef[]) => void;
  onChangeMatchedRules: (next: ProfileRuleBinding[]) => void;
  onChangeOwnedRules: (next: Rule[]) => void;
  onToggleReassignCustomRule: (ruleId: string) => void;
  reassignedCustomRuleIds: ReadonlySet<string>;
}

export function PolicyEntrySection({
  policyId,
  policyName,
  activeTab,
  onChangeActiveTab,
  mergedGroups,
  matchedRules,
  ownedRules,
  otherCustomRules,
  allPolicies,
  topology,
  shadowing,
  diagnostics,
  onChangeMergedGroups,
  onChangeMatchedRules,
  onChangeOwnedRules,
  onToggleReassignCustomRule,
  reassignedCustomRuleIds,
}: PolicyEntrySectionProps) {
  const { t } = useTranslation();

  const [internalTab, setInternalTab] = useState<EntryTab>(() => {
    if (mergedGroups.length > 0) return "mergedGroups";
    if (matchedRules.length > 0) return "matchedRules";
    if (ownedRules.length > 0) return "customRules";
    return "mergedGroups";
  });
  const tab = activeTab ?? internalTab;
  const setTab = (next: EntryTab) => {
    setInternalTab(next);
    onChangeActiveTab?.(next);
  };
  const [groupQuery, setGroupQuery] = useState("");
  const [expandedGroupKey, setExpandedGroupKey] = useState<string | null>(null);
  const [existingRuleQuery, setExistingRuleQuery] = useState("");
  const [addingRule, setAddingRule] = useState(false);
  const [editingRuleId, setEditingRuleId] = useState<string | null>(null);

  // Pin initial selection order so toggling a group does not teleport rows under the pointer.
  const initialSelectedKeysRef = useRef<Set<string>>(new Set(mergedGroups.map(groupTargetRefKey)));

  const selectedGroupKeys = useMemo(
    () => new Set(mergedGroups.map(groupTargetRefKey)),
    [mergedGroups]
  );

  const selectedMatchedKeys = useMemo(
    () => new Set(matchedRules.map((b) => normalizeRuleBindingKey(b.condition, b.modifiers))),
    [matchedRules]
  );

  const parentsByMember = useMemo(() => buildParentsByMemberMap(topology), [topology]);

  const groupOptions = useMemo<GroupOption[]>(() => {
    if (!topology) return [];
    const options: GroupOption[] = [];
    const seenResolved = new Set<string>();

    const pushOpt = (ref: ProfileGroupRef, label: string) => {
      const resolved = resolveProfileGroupName(ref, topology);
      if (!resolved || seenResolved.has(resolved)) return;
      seenResolved.add(resolved);
      const directRules = topology.profileRulesByTarget[resolved] ?? [];
      if (directRules.length > 0) {
        options.push({
          key: groupTargetRefKey(ref),
          ref,
          label,
          resolvedName: resolved,
          ruleCount: directRules.length,
          rules: directRules,
          inheritedViaGroups: [],
        });
        return;
      }
      const inherited = collectInheritedGroupRules(resolved, topology, parentsByMember);
      options.push({
        key: groupTargetRefKey(ref),
        ref,
        label,
        resolvedName: resolved,
        ruleCount: 0,
        rules: inherited.rules,
        inheritedViaGroups: inherited.viaGroups,
      });
    };

    for (const source of topology.sources) {
      if (source.mode === "full") {
        for (const g of source.groups) {
          const label =
            topology.sources.length > 1 ? `${source.label} · ${g.original}` : g.original;
          pushOpt({ kind: "profileGroup", profileId: source.profileId, group: g.original }, label);
        }
      }
      if (source.exitGroup && source.exitGroup !== topology.mainGroup) {
        pushOpt(
          { kind: "profileDefault", profileId: source.profileId },
          `${source.label} · ${t("policies.detail.usage.defaultExit")} (${source.exitGroup})`
        );
      }
    }

    if (topology.mainGroup) {
      pushOpt(
        { kind: "mainGroup" },
        `${t("policies.detail.usage.mainGroup")} (${topology.mainGroup})`
      );
    }

    const pinned = initialSelectedKeysRef.current;
    // Sort initially selected first, then direct-rule groups, then inherited-rule groups, then alphabetically.
    return options.sort((a, b) => {
      const aSelected = pinned.has(a.key) ? 0 : 1;
      const bSelected = pinned.has(b.key) ? 0 : 1;
      if (aSelected !== bSelected) return aSelected - bSelected;
      if (a.ruleCount !== b.ruleCount) return b.ruleCount - a.ruleCount;
      if (a.rules.length !== b.rules.length) return b.rules.length - a.rules.length;
      return a.label.localeCompare(b.label);
    });
  }, [topology, parentsByMember, t]);

  const groupOptionByResolved = useMemo(
    () => new Map(groupOptions.map((opt) => [opt.resolvedName, opt])),
    [groupOptions]
  );

  const reassignedCustomRules = useMemo(
    () => otherCustomRules.filter((r) => reassignedCustomRuleIds.has(r.id)),
    [otherCustomRules, reassignedCustomRuleIds]
  );

  const filteredGroups = useMemo(() => {
    const q = groupQuery.trim().toLowerCase();
    if (!q) return groupOptions;
    return groupOptions.filter(
      (opt) => opt.label.toLowerCase().includes(q) || opt.resolvedName.toLowerCase().includes(q)
    );
  }, [groupOptions, groupQuery]);

  const totalSelectedGroupRules = useMemo(() => {
    let total = 0;
    for (const opt of groupOptions) {
      if (selectedGroupKeys.has(opt.key)) total += opt.ruleCount;
    }
    return total;
  }, [groupOptions, selectedGroupKeys]);

  const profileRuleItems = useMemo<ExistingRuleItem[]>(() => {
    if (!topology) return [];
    const items: ExistingRuleItem[] = [];
    const seenSubKeys = new Set<string>();
    for (const [targetName, entries] of Object.entries(topology.profileRulesByTarget)) {
      for (const entry of entries) {
        const bindingKey = normalizeRuleBindingKey(entry.condition, entry.modifiers);
        if (seenSubKeys.has(bindingKey)) continue;
        seenSubKeys.add(bindingKey);
        items.push({
          id: `profile:${bindingKey}`,
          kind: "profile",
          condition: entry.condition,
          modifiers: entry.modifiers,
          originalTarget: targetName,
          bindingKey,
        });
      }
    }
    return items;
  }, [topology]);

  const customRuleItems = useMemo<ExistingRuleItem[]>(
    () =>
      otherCustomRules.map((rule) => ({
        id: `custom:${rule.id}`,
        kind: "custom" as const,
        condition: rule.condition,
        modifiers: rule.modifiers,
        originalTarget: describeTargetLabel(rule.target, topology, allPolicies),
        bindingKey: normalizeRuleBindingKey(rule.condition, rule.modifiers),
        ruleId: rule.id,
      })),
    [otherCustomRules, topology, allPolicies]
  );

  const existingRuleItems = useMemo<ExistingRuleItem[]>(
    () => [...customRuleItems, ...profileRuleItems],
    [customRuleItems, profileRuleItems]
  );

  const filteredExistingRules = useMemo(() => {
    const q = existingRuleQuery.trim().toLowerCase();
    if (!q) return existingRuleItems;
    return existingRuleItems.filter(
      (item) =>
        item.condition.toLowerCase().includes(q) || item.originalTarget.toLowerCase().includes(q)
    );
  }, [existingRuleItems, existingRuleQuery]);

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

  const toggleGroup = (ref: ProfileGroupRef) => {
    const key = groupTargetRefKey(ref);
    if (selectedGroupKeys.has(key)) {
      onChangeMergedGroups(mergedGroups.filter((g) => groupTargetRefKey(g) !== key));
    } else {
      onChangeMergedGroups([...mergedGroups, ref]);
    }
  };

  const toggleMatchedProfileRule = (binding: ProfileRuleBinding) => {
    const key = normalizeRuleBindingKey(binding.condition, binding.modifiers);
    if (selectedMatchedKeys.has(key)) {
      onChangeMatchedRules(
        matchedRules.filter(
          (item) => normalizeRuleBindingKey(item.condition, item.modifiers) !== key
        )
      );
    } else {
      onChangeMatchedRules([...matchedRules, binding]);
    }
  };

  const mergedError = diagnostics.find(
    (d) => d.owner.kind === "policy" && d.owner.id === policyId && d.field === "mergedGroups"
  )?.message;

  return (
    <section className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <SectionLabel>{t("policies.detail.entry.title")}</SectionLabel>
        <SegmentedControl<EntryTab>
          value={tab}
          ariaLabel={t("policies.detail.entry.tabsAria")}
          options={[
            {
              id: "mergedGroups",
              label: `${t("policies.detail.entry.tabMergedGroups")} (${mergedGroups.length})`,
            },
            {
              id: "matchedRules",
              label: `${t("policies.detail.entry.tabMatchedRules")} (${matchedRules.length + reassignedCustomRuleIds.size})`,
            },
            {
              id: "customRules",
              label: `${t("policies.detail.entry.tabCustomRules")} (${ownedRules.length})`,
            },
          ]}
          onChange={setTab}
        />
      </div>

      <div className="space-y-3 border-t border-line pt-3.5">
        {mergedError && <p className="text-caption text-danger">{mergedError}</p>}

        {tab === "mergedGroups" && (
          <div className="space-y-2.5">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <SearchInput
                value={groupQuery}
                onChange={setGroupQuery}
                ariaLabel={t("policies.detail.entry.searchGroupsPlaceholder")}
                placeholder={t("policies.detail.entry.searchGroupsPlaceholder")}
                className="w-64"
              />
              {mergedGroups.length > 0 && (
                <span className="text-caption text-fg-muted">
                  {t("policies.detail.entry.selectedGroupsCount", {
                    count: mergedGroups.length,
                    rules: totalSelectedGroupRules,
                  })}
                </span>
              )}
            </div>

            {filteredGroups.length === 0 ? (
              <EmptyState className="border-y border-line py-8">
                {groupOptions.length === 0
                  ? t("policies.detail.entry.noProfileGroups")
                  : t("policies.detail.entry.noMatchingProfileGroups")}
              </EmptyState>
            ) : (
              <div className="divide-y divide-line border-y border-line">
                {filteredGroups.map((opt) => {
                  const selected = selectedGroupKeys.has(opt.key);
                  const owner = shadowing.groupOwnerByTarget.get(opt.resolvedName);
                  const shadowedByOther = owner && owner.policyId !== policyId ? owner : null;
                  const isExpanded = expandedGroupKey === opt.key;

                  const isInheritedOnly = opt.ruleCount === 0 && opt.rules.length > 0;
                  const parentOpt = isInheritedOnly
                    ? groupOptionByResolved.get(opt.inheritedViaGroups[0])
                    : undefined;
                  const parentSelected = parentOpt ? selectedGroupKeys.has(parentOpt.key) : false;
                  const canExpand = opt.rules.length > 0;
                  const viaText = opt.inheritedViaGroups.join(" / ");
                  const rowSummary = (
                    <>
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span className="truncate text-xs font-medium text-fg">{opt.label}</span>
                          <Badge variant="neutral" mono>
                            {isInheritedOnly
                              ? t("policies.detail.entry.groupInheritedRuleCount", {
                                  count: opt.rules.length,
                                  via: viaText,
                                })
                              : t("policies.detail.entry.groupRuleCount", { count: opt.ruleCount })}
                          </Badge>
                          {shadowedByOther && (
                            <Badge variant="warning">
                              {t("policies.detail.entry.shadowedByRank", {
                                rank: shadowedByOther.rank,
                                name: shadowedByOther.policyName,
                              })}
                            </Badge>
                          )}
                        </div>
                      </div>
                      {canExpand && (
                        <Icon
                          icon={isExpanded ? ChevronDown : ChevronRight}
                          size="xs"
                          className="shrink-0 text-fg-muted"
                        />
                      )}
                    </>
                  );

                  const renderActionButton = () => {
                    if (opt.ruleCount > 0 || selected) {
                      const actionLabel = selected
                        ? t("policies.detail.egress.selected")
                        : t("policies.detail.egress.select");
                      return (
                        <Button
                          size="xs"
                          variant={selected ? "primary" : "secondary"}
                          aria-pressed={selected}
                          aria-label={`${actionLabel} ${opt.label}`}
                          onClick={() => toggleGroup(opt.ref)}
                          className="shrink-0"
                        >
                          {selected && <Icon icon={Check} size="xs" />}
                          {actionLabel}
                        </Button>
                      );
                    }
                    if (parentOpt) {
                      const actionLabel = parentSelected
                        ? t("policies.detail.entry.parentSelected")
                        : t("policies.detail.entry.selectParentGroup");
                      return (
                        <Button
                          size="xs"
                          variant={parentSelected ? "primary" : "secondary"}
                          aria-pressed={parentSelected}
                          aria-label={`${actionLabel} ${parentOpt.label}`}
                          title={t("policies.detail.entry.selectParentGroupTitle", {
                            parent: parentOpt.label,
                          })}
                          onClick={() => toggleGroup(parentOpt.ref)}
                          className="shrink-0"
                        >
                          {parentSelected && <Icon icon={Check} size="xs" />}
                          {actionLabel}
                        </Button>
                      );
                    }
                    return (
                      <Button
                        size="xs"
                        variant="ghost"
                        disabled
                        title={t("policies.detail.entry.noDirectRulesDisabled")}
                        className="shrink-0"
                      >
                        {t("policies.detail.egress.select")}
                      </Button>
                    );
                  };

                  return (
                    <div key={opt.key} className="py-2">
                      <div className="flex items-center gap-2">
                        {renderActionButton()}
                        {canExpand ? (
                          <UnstyledButton
                            aria-label={opt.label}
                            aria-expanded={isExpanded}
                            onClick={() => setExpandedGroupKey(isExpanded ? null : opt.key)}
                            className={cn(
                              FOCUS_RING_INSET_CLASS,
                              "flex min-w-0 flex-1 items-center justify-between gap-2 rounded px-1 py-0.5 text-left transition-colors hover:bg-subtle/50"
                            )}
                          >
                            {rowSummary}
                          </UnstyledButton>
                        ) : (
                          <div className="flex min-w-0 flex-1 items-center justify-between gap-2 px-1 py-0.5">
                            {rowSummary}
                          </div>
                        )}
                      </div>
                      {isExpanded && opt.rules.length > 0 && (
                        <div className="mt-2 ml-8 border-l border-line pl-3">
                          {isInheritedOnly && (
                            <p className="pb-1.5 text-caption text-fg-muted">
                              {t("policies.detail.entry.groupInheritedRuleHint", { via: viaText })}
                            </p>
                          )}
                          <div
                            className="flex flex-col"
                            style={{ height: `${Math.min(opt.rules.length * 26, 208)}px` }}
                          >
                            <VirtualList
                              items={opt.rules}
                              estimateSize={26}
                              renderItem={(r) => (
                                <div className="flex h-full items-center justify-between gap-2 border-b border-line/50 pr-1 text-caption">
                                  <Num className="truncate text-fg-secondary">
                                    {r.condition}
                                    {r.modifiers.length > 0 ? `,${r.modifiers.join(",")}` : ""}
                                  </Num>
                                  {isInheritedOnly &&
                                    opt.inheritedViaGroups.length > 1 &&
                                    r.viaGroup && <Badge variant="neutral">{r.viaGroup}</Badge>}
                                </div>
                              )}
                            />
                          </div>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {tab === "matchedRules" && (
          <div className="space-y-2.5">
            {(matchedRules.length > 0 || reassignedCustomRules.length > 0) && (
              <div className="space-y-1.5">
                <div className="text-caption text-fg-muted">
                  {t("policies.detail.entry.selectedMatchedRulesCount", {
                    count: matchedRules.length + reassignedCustomRules.length,
                  })}
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {reassignedCustomRules.map((rule) => (
                    <Badge key={`reassign:${rule.id}`} variant="neutral" className="gap-1 pr-1">
                      <Num className="text-caption">{rule.condition}</Num>
                      <Button
                        size="icon-xs"
                        variant="ghost"
                        aria-label={t("policies.detail.rules.deleteAria")}
                        onClick={() => onToggleReassignCustomRule(rule.id)}
                      >
                        <Icon icon={X} size="xs" />
                      </Button>
                    </Badge>
                  ))}
                  {matchedRules.map((b) => {
                    const key = normalizeRuleBindingKey(b.condition, b.modifiers);
                    const owner = shadowing.ruleOwnerByKey.get(key);
                    const shadowedByOther = owner && owner.policyId !== policyId ? owner : null;
                    return (
                      <Badge
                        key={key}
                        variant={shadowedByOther ? "warning" : "neutral"}
                        className="gap-1 pr-1"
                      >
                        <Num className="text-caption">{b.condition}</Num>
                        {shadowedByOther && (
                          <span className="text-caption">· #{shadowedByOther.rank}</span>
                        )}
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          aria-label={t("policies.detail.rules.deleteAria")}
                          onClick={() => toggleMatchedProfileRule(b)}
                        >
                          <Icon icon={X} size="xs" />
                        </Button>
                      </Badge>
                    );
                  })}
                </div>
              </div>
            )}

            <div className="flex flex-wrap items-center justify-between gap-2">
              <SearchInput
                value={existingRuleQuery}
                onChange={setExistingRuleQuery}
                ariaLabel={t("policies.detail.entry.searchExistingRulesPlaceholder")}
                placeholder={t("policies.detail.entry.searchExistingRulesPlaceholder")}
                className="flex-1"
              />
            </div>

            {otherCustomRules.length > 0 && (
              <p className="text-caption text-fg-muted">
                {t("policies.detail.entry.reassignCustomHint")}
              </p>
            )}

            <div className="flex h-56 flex-col border-y border-line">
              <VirtualList
                items={filteredExistingRules}
                estimateSize={36}
                empty={
                  <EmptyState className="h-full py-8">
                    {existingRuleItems.length === 0
                      ? t("policies.detail.entry.noAvailableExistingRules")
                      : t("policies.detail.entry.noExistingRules")}
                  </EmptyState>
                }
                renderItem={(item) => {
                  const isProfileRule = item.kind === "profile";
                  const selected = isProfileRule
                    ? selectedMatchedKeys.has(item.bindingKey)
                    : Boolean(item.ruleId && reassignedCustomRuleIds.has(item.ruleId));
                  const owner = isProfileRule
                    ? shadowing.ruleOwnerByKey.get(item.bindingKey)
                    : undefined;
                  const shadowedByOther = owner && owner.policyId !== policyId ? owner : null;
                  const sourceBadgeLabel = isProfileRule
                    ? item.originalTarget
                    : t("policies.detail.entry.myRuleTag");
                  const actionLabel = selected
                    ? t("policies.detail.egress.selected")
                    : t("policies.detail.egress.select");
                  return (
                    <div className="flex h-full items-center justify-between gap-2 border-b border-line/60 px-1 text-xs">
                      <div className="flex min-w-0 flex-1 items-center gap-1.5">
                        <Num className="truncate text-fg">{item.condition}</Num>
                        <Badge variant="neutral">{sourceBadgeLabel}</Badge>
                        {shadowedByOther && (
                          <Badge variant="warning">
                            {t("policies.detail.entry.shadowedByRank", {
                              rank: shadowedByOther.rank,
                              name: shadowedByOther.policyName,
                            })}
                          </Badge>
                        )}
                      </div>
                      <Button
                        size="xs"
                        variant={selected ? "secondary" : "ghost"}
                        aria-pressed={selected}
                        aria-label={`${actionLabel} ${item.condition}`}
                        onClick={() => {
                          if (isProfileRule) {
                            toggleMatchedProfileRule({
                              condition: item.condition,
                              modifiers: item.modifiers,
                            });
                          } else if (item.ruleId) {
                            onToggleReassignCustomRule(item.ruleId);
                          }
                        }}
                      >
                        {actionLabel}
                      </Button>
                    </div>
                  );
                }}
              />
            </div>
          </div>
        )}

        {tab === "customRules" && (
          <div className="space-y-2.5">
            <div className="flex items-center justify-between gap-2">
              <span className="text-caption text-fg-muted">
                {t("policies.list.ruleCount", { count: ownedRules.length })}
              </span>
              <Button size="xs" variant="secondary" onClick={() => setAddingRule(true)}>
                <Icon icon={Plus} size="xs" />
                {t("policies.detail.rules.add")}
              </Button>
            </div>

            {addingRule && (
              <RuleConditionBuilder
                autoFocus
                showPresets
                targetPreview={policyName || t("policies.list.unnamed")}
                submitLabel={t("policies.detail.rules.save")}
                cancelLabel={t("ui.cancel")}
                onSubmit={({ condition, modifiers }) => {
                  const newRule: Rule = {
                    id: createRuleId(),
                    condition,
                    target: { kind: "policy", id: policyId },
                    modifiers,
                    enabled: true,
                  };
                  onChangeOwnedRules([newRule, ...ownedRules]);
                  setAddingRule(false);
                }}
                onCancel={() => setAddingRule(false)}
              />
            )}

            {!addingRule && ownedRules.length === 0 && (
              <EmptyState className="border-y border-line py-8">
                {t("policies.detail.rules.empty")}
              </EmptyState>
            )}

            {ownedRules.length > 0 && (
              <div className="divide-y divide-line border-y border-line">
                {ownedRules.map((rule) => {
                  const rDiags = ruleDiagsById.get(rule.id) ?? [];
                  const isEditing = editingRuleId === rule.id;
                  const key = normalizeRuleBindingKey(rule.condition, rule.modifiers);
                  const owner = shadowing.customRuleOwnerByKey.get(key);
                  const shadowedByOther =
                    rule.enabled && owner && owner.policyId && owner.policyId !== policyId
                      ? owner
                      : null;
                  return (
                    <div key={rule.id} className="space-y-2 py-2">
                      {isEditing ? (
                        <RuleConditionBuilder
                          autoFocus
                          initialCondition={rule.condition}
                          initialModifiers={rule.modifiers}
                          targetPreview={policyName || t("policies.list.unnamed")}
                          submitLabel={t("policies.detail.rules.save")}
                          cancelLabel={t("ui.cancel")}
                          onSubmit={({ condition, modifiers }) => {
                            onChangeOwnedRules(
                              ownedRules.map((r) =>
                                r.id === rule.id ? { ...r, condition, modifiers } : r
                              )
                            );
                            setEditingRuleId(null);
                          }}
                          onCancel={() => setEditingRuleId(null)}
                        />
                      ) : (
                        <div className="flex items-center justify-between gap-2">
                          <div className="min-w-0 flex-1 space-y-0.5">
                            <div className="flex flex-wrap items-center gap-1.5">
                              <Num className="truncate text-xs text-fg">{rule.condition}</Num>
                              {rule.modifiers.length > 0 && (
                                <Badge variant="neutral" mono>
                                  {rule.modifiers.join(",")}
                                </Badge>
                              )}
                              {shadowedByOther && (
                                <Badge variant="warning">
                                  {t("policies.detail.entry.shadowedByRank", {
                                    rank: shadowedByOther.rank,
                                    name: shadowedByOther.policyName,
                                  })}
                                </Badge>
                              )}
                            </div>
                            {rDiags.map((d, idx) => (
                              <p
                                key={`${d.code}-${idx}`}
                                className={
                                  d.severity === "error"
                                    ? "text-caption text-danger"
                                    : "text-caption text-warning"
                                }
                              >
                                {d.message}
                              </p>
                            ))}
                          </div>
                          <div className="flex shrink-0 items-center gap-1">
                            <Switch
                              checked={rule.enabled}
                              label={t("policies.detail.rules.toggleAria")}
                              onCheckedChange={(checked) =>
                                onChangeOwnedRules(
                                  ownedRules.map((r) =>
                                    r.id === rule.id ? { ...r, enabled: checked } : r
                                  )
                                )
                              }
                            />
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              aria-label={t("policies.detail.rules.editAria")}
                              onClick={() => setEditingRuleId(rule.id)}
                            >
                              <Icon icon={Pencil} size="xs" />
                            </Button>
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              aria-label={t("policies.detail.rules.deleteAria")}
                              onClick={() =>
                                onChangeOwnedRules(ownedRules.filter((r) => r.id !== rule.id))
                              }
                            >
                              <Icon icon={Trash2} size="xs" className="text-danger" />
                            </Button>
                          </div>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}
      </div>
    </section>
  );
}
