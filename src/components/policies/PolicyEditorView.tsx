import { useEffect, useMemo, useRef, useState } from "react";
import { ArrowLeft, Check, ChevronDown, ChevronRight, Plus, Trash2, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  EmptyState,
  FormField,
  Icon,
  InlineAlert,
  Input,
  PageHeader,
  SectionLabel,
  Select,
  ToolbarGroup,
} from "@/components/ui";
import { createPolicyId } from "@/lib/policyDraft";
import {
  computePolicyShadowing,
  describeTargetLabel,
  groupTargetRefKey,
  validateDraftLocally,
} from "@/lib/policyModel";
import {
  allocateUniquePolicyName,
  applySchedulerPreset,
  createPolicyFromTemplate,
  createScenarioPresetBundle,
  normalizeRuleConditionKey,
  SCENARIO_PRESETS,
  type ScenarioPresetId,
  type SchedulerPresetId,
} from "@/lib/policyTemplates";
import type {
  GroupTargetRef,
  LocalizedDiagnostic,
  OverrideFileV2,
  Placement,
  PlacementPosition,
  Policy,
  PolicyTopology,
  ProxyNode,
  Rule,
} from "@/types/vanta";
import { useAppStore } from "@/stores/useAppStore";
import { DeletePolicyDialog } from "./DeletePolicyDialog";
import { PolicyEgressSection } from "./PolicyEgressSection";
import { PolicyEntrySection } from "./PolicyEntrySection";

function encodeJson(value: unknown): string {
  return value ? JSON.stringify(value) : "";
}

function decodeJson<T>(raw: string): T | null {
  if (!raw) return null;
  try {
    return JSON.parse(raw) as T;
  } catch {
    return null;
  }
}

function placementPositionValue(position: PlacementPosition): "first" | "last" | "index" {
  if (position.kind === "last") return "last";
  if (position.kind === "index") return "index";
  return "first";
}

interface PolicyEditorViewProps {
  mode: "create" | "edit";
  initialPolicy: Policy | null;
  baseOverrides: OverrideFileV2;
  topology: PolicyTopology | null;
  previewNodes: readonly string[];
  runtimeNodes: Record<string, ProxyNode>;
  coreRunning: boolean;
  applying: boolean;
  serverDiagnostics: readonly LocalizedDiagnostic[] | null;
  onSave: (nextOverrides: OverrideFileV2) => Promise<void>;
  onDelete?: (policyId: string) => Promise<void>;
  onCancel: () => void;
  onClearServerDiagnostics?: () => void;
}

const INLINE_MAPPED_POLICY_FIELDS = new Set([
  "name",
  "egress.include",
  "egress.customFilter",
  "egress.customExclude",
  "egress.nodes",
  "scheduler",
  "scheduler.url",
  "mergedGroups",
  "placements",
]);

function getInitialEntryTab(
  initialPolicy: Policy | null,
  rules: readonly Rule[]
): "mergedGroups" | "matchedRules" | "customRules" {
  if ((initialPolicy?.mergedGroups?.length ?? 0) > 0) return "mergedGroups";
  if ((initialPolicy?.matchedRules?.length ?? 0) > 0) return "matchedRules";
  if (
    initialPolicy &&
    rules.some((r) => r.target.kind === "policy" && r.target.id === initialPolicy.id)
  ) {
    return "customRules";
  }
  return "mergedGroups";
}

function buildInitialPolicy(
  baseOverrides: OverrideFileV2,
  topology: PolicyTopology | null,
  existing: Policy | null
): Policy {
  if (existing) {
    return {
      ...existing,
      mergedGroups: [...(existing.mergedGroups ?? [])],
      matchedRules: [...(existing.matchedRules ?? [])],
      placements: [...(existing.placements ?? [])],
    };
  }
  return {
    id: createPolicyId(),
    name: allocateUniquePolicyName("", baseOverrides, topology),
    enabled: false,
    egress: { kind: "filter", include: [], exclude: [] },
    scheduler: { kind: "url-test", interval: 600, tolerance: 150 },
    mergedGroups: [],
    matchedRules: [],
    placements: [],
  };
}

function isPolicyOwnedRule(rule: Rule, policyId: string): boolean {
  return rule.target.kind === "policy" && rule.target.id === policyId;
}

/** Rebuild the rule list with edited rules in place, keeping untouched rules at their positions. */
function mergeCandidateRules(
  baseRules: readonly Rule[],
  ownedRules: readonly Rule[],
  reassignedCustomRuleIds: ReadonlySet<string>,
  policyId: string
): Rule[] {
  const ownedById = new Map(ownedRules.map((rule) => [rule.id, rule]));
  const baseOwnedRuleIds = new Set<string>();
  const rules: Rule[] = [];

  for (const baseRule of baseRules) {
    if (isPolicyOwnedRule(baseRule, policyId)) {
      baseOwnedRuleIds.add(baseRule.id);
      const edited = ownedById.get(baseRule.id);
      if (edited) rules.push(edited);
      continue;
    }
    if (reassignedCustomRuleIds.has(baseRule.id)) {
      rules.push({ ...baseRule, enabled: true, target: { kind: "policy", id: policyId } });
    } else {
      rules.push(baseRule);
    }
  }

  const addedOwnedRules = ownedRules.filter((rule) => !baseOwnedRuleIds.has(rule.id));
  if (addedOwnedRules.length > 0) {
    const firstOwnedIdx = rules.findIndex((rule) => isPolicyOwnedRule(rule, policyId));
    rules.splice(firstOwnedIdx >= 0 ? firstOwnedIdx : 0, 0, ...addedOwnedRules);
  }
  return rules;
}

export function PolicyEditorView({
  mode,
  initialPolicy,
  baseOverrides,
  topology,
  previewNodes,
  runtimeNodes,
  coreRunning,
  applying,
  serverDiagnostics,
  onSave,
  onDelete,
  onCancel,
  onClearServerDiagnostics,
}: PolicyEditorViewProps) {
  const { t } = useTranslation();
  const filterInfoNodes = useAppStore((s) => s.filterInfoNodes);

  const [policy, setPolicy] = useState<Policy>(() =>
    buildInitialPolicy(baseOverrides, topology, initialPolicy)
  );
  const [ownedRules, setOwnedRules] = useState<Rule[]>(() =>
    initialPolicy ? baseOverrides.rules.filter((r) => isPolicyOwnedRule(r, initialPolicy.id)) : []
  );
  const [reassignedCustomRuleIds, setReassignedCustomRuleIds] = useState<Set<string>>(
    () => new Set()
  );
  const [entryTab, setEntryTab] = useState<"mergedGroups" | "matchedRules" | "customRules">(() =>
    getInitialEntryTab(initialPolicy, baseOverrides.rules)
  );
  const [advancedPlacementOpen, setAdvancedPlacementOpen] = useState(
    () => (initialPolicy?.placements?.length ?? 0) > 0
  );
  const [newParentEncoded, setNewParentEncoded] = useState("");
  const [confirmDeleteOpen, setConfirmDeleteOpen] = useState(false);
  const [externalChanged, setExternalChanged] = useState(false);
  const baseSnapshotRef = useRef(baseOverrides);

  // In edit mode the editor keeps its own saved-state snapshot. If `policySaved` changes
  // elsewhere while the editor is open, surface the conflict instead of silently overwriting
  // the external update on save.
  useEffect(() => {
    if (mode !== "edit") return;
    if (baseOverrides === baseSnapshotRef.current) return;
    if (applying) return;
    setExternalChanged(true);
  }, [baseOverrides, mode, applying]);

  const reloadFromBase = () => {
    const savedPolicy = baseOverrides.policies.find((p) => p.id === policy.id) ?? null;
    if (!savedPolicy) {
      onCancel();
      return;
    }
    onClearServerDiagnostics?.();
    setPolicy(buildInitialPolicy(baseOverrides, topology, savedPolicy));
    setOwnedRules(baseOverrides.rules.filter((r) => isPolicyOwnedRule(r, savedPolicy.id)));
    setReassignedCustomRuleIds(new Set());
    baseSnapshotRef.current = baseOverrides;
    setExternalChanged(false);
  };

  const keepLocalEdits = () => {
    baseSnapshotRef.current = baseOverrides;
    setExternalChanged(false);
  };

  const otherPolicies = useMemo(
    () => baseOverrides.policies.filter((p) => p.id !== policy.id),
    [baseOverrides.policies, policy.id]
  );

  const otherCustomRules = useMemo(
    () => baseOverrides.rules.filter((r) => !isPolicyOwnedRule(r, policy.id)),
    [baseOverrides.rules, policy.id]
  );

  const updatePolicy = (updater: (prev: Policy) => Policy) => {
    onClearServerDiagnostics?.();
    setPolicy(updater);
  };

  // Assemble candidate overrides for live validation & shadowing preview without mutating global store.
  const candidateOverrides = useMemo<OverrideFileV2>(() => {
    const policies =
      mode === "create"
        ? [policy, ...baseOverrides.policies]
        : baseOverrides.policies.map((p) => (p.id === policy.id ? policy : p));
    return {
      version: 2,
      policies,
      rules: mergeCandidateRules(
        baseOverrides.rules,
        ownedRules,
        reassignedCustomRuleIds,
        policy.id
      ),
    };
  }, [mode, policy, baseOverrides, ownedRules, reassignedCustomRuleIds]);

  // Always validate & compute shadowing as if the currently edited policy were enabled,
  // so creating a new (default-disabled) policy or editing a disabled policy still gets full
  // live validation and priority shadowing feedback before saving.
  const validationOverrides = useMemo<OverrideFileV2>(
    () => ({
      ...candidateOverrides,
      policies: candidateOverrides.policies.map((p) =>
        p.id === policy.id ? { ...p, enabled: true } : p
      ),
    }),
    [candidateOverrides, policy.id]
  );

  const shadowing = useMemo(
    () => computePolicyShadowing(validationOverrides, topology),
    [validationOverrides, topology]
  );

  const localDiagnostics = useMemo(
    () => validateDraftLocally(validationOverrides, topology, shadowing, filterInfoNodes),
    [validationOverrides, topology, shadowing, filterInfoNodes]
  );

  const mergedDiagnostics = useMemo(() => {
    if (!serverDiagnostics || serverDiagnostics.length === 0) return localDiagnostics;
    // Prefer server diagnostics for errors returned on failed save, fallback to local live validation.
    const serverErrors = serverDiagnostics.filter((d) => d.severity === "error");
    return serverErrors.length > 0 ? serverDiagnostics : localDiagnostics;
  }, [serverDiagnostics, localDiagnostics]);

  const policyDiags = useMemo(
    () => mergedDiagnostics.filter((d) => d.owner.kind === "policy" && d.owner.id === policy.id),
    [mergedDiagnostics, policy.id]
  );
  const fieldError = (field: string): string | undefined =>
    policyDiags.find((d) => d.severity === "error" && d.field === field)?.message;
  const fieldWarning = (field: string): string | undefined =>
    policyDiags.find((d) => d.severity === "warning" && d.field === field)?.message;

  const placementError = fieldError("placements");
  const showAdvancedPlacement = advancedPlacementOpen || Boolean(placementError);
  const nameError = !policy.name.trim() ? t("policies.validation.nameEmpty") : fieldError("name");

  const ownedRuleIdSet = useMemo(() => new Set(ownedRules.map((r) => r.id)), [ownedRules]);

  const firstBlockingError = useMemo(
    () =>
      (!policy.name.trim() ? t("policies.validation.nameEmpty") : null) ??
      mergedDiagnostics.find((d) => d.severity === "error")?.message ??
      null,
    [mergedDiagnostics, policy.name, t]
  );

  const unmappedBlockingError = useMemo(() => {
    if (!policy.name.trim()) return null;
    return (
      mergedDiagnostics.find((d) => {
        if (d.severity !== "error") return false;
        if (
          d.owner.kind === "policy" &&
          d.owner.id === policy.id &&
          d.field &&
          INLINE_MAPPED_POLICY_FIELDS.has(d.field)
        ) {
          return false;
        }
        // Owned rule errors are only rendered inline while the custom-rules tab is active.
        if (
          d.owner.kind === "rule" &&
          ownedRuleIdSet.has(d.owner.id) &&
          entryTab === "customRules"
        ) {
          return false;
        }
        return true;
      })?.message ?? null
    );
  }, [mergedDiagnostics, policy.id, policy.name, ownedRuleIdSet, entryTab]);

  const parentOptions = useMemo<Array<{ ref: GroupTargetRef; label: string }>>(() => {
    const options: Array<{ ref: GroupTargetRef; label: string }> = [];
    if (topology) {
      if (topology.mainGroup) {
        options.push({
          ref: { kind: "mainGroup" },
          label: `${t("policies.detail.usage.mainGroup")} → ${topology.mainGroup}`,
        });
      }
      for (const source of topology.sources) {
        if (source.exitGroup && source.exitGroup !== topology.mainGroup) {
          options.push({
            ref: { kind: "profileDefault", profileId: source.profileId },
            label: `${source.label} · ${t("policies.detail.usage.defaultExit")} → ${source.exitGroup}`,
          });
        }
        if (source.mode === "full") {
          for (const g of source.groups) {
            options.push({
              ref: { kind: "profileGroup", profileId: source.profileId, group: g.original },
              label:
                g.resolved !== g.original
                  ? `${source.label} · ${g.original} → ${g.resolved}`
                  : `${source.label} · ${g.original}`,
            });
          }
        }
      }
    }
    for (const other of otherPolicies) {
      if (!other.enabled) continue;
      options.push({
        ref: { kind: "policy", id: other.id },
        label: `${t("policies.detail.usage.policyPrefix")} · ${other.name}`,
      });
    }
    return options;
  }, [topology, otherPolicies, t]);

  const existingParentKeys = useMemo(
    () => new Set(policy.placements.map((pl) => groupTargetRefKey(pl.parent))),
    [policy.placements]
  );

  const addableParentOptions = useMemo(
    () => parentOptions.filter((opt) => !existingParentKeys.has(groupTargetRefKey(opt.ref))),
    [parentOptions, existingParentKeys]
  );

  const applyQuickPreset = (presetId: "traffic" | "group") => {
    const { policy: sample } = createPolicyFromTemplate(presetId, baseOverrides, topology);
    updatePolicy((prev) => ({
      ...sample,
      id: prev.id,
      enabled: prev.enabled,
      mergedGroups: prev.mergedGroups,
      matchedRules: prev.matchedRules,
    }));
    if (sample.placements.length > 0) setAdvancedPlacementOpen(true);
  };

  const applyScenarioPreset = (presetId: ScenarioPresetId) => {
    const { policy: sample, rules: presetRules } = createScenarioPresetBundle(
      presetId,
      baseOverrides,
      topology
    );
    const existingConditions = new Set(
      otherCustomRules
        .filter((rule) => rule.enabled)
        .map((rule) => normalizeRuleConditionKey(rule.condition))
    );
    const nextOwnedRules = presetRules
      .filter((rule) => !existingConditions.has(normalizeRuleConditionKey(rule.condition)))
      .map((rule) => ({
        ...rule,
        target: { kind: "policy" as const, id: policy.id },
      }));
    updatePolicy((prev) => ({
      ...sample,
      id: prev.id,
      enabled: prev.enabled,
      mergedGroups: prev.mergedGroups,
      matchedRules: prev.matchedRules,
    }));
    setOwnedRules(nextOwnedRules);
    setEntryTab("customRules");
  };

  const applyQuickScheduler = (preset: SchedulerPresetId) => {
    updatePolicy((prev) => applySchedulerPreset(prev, preset));
  };

  const handleAddPlacement = () => {
    const parent = decodeJson<GroupTargetRef>(newParentEncoded);
    if (!parent) return;
    if (existingParentKeys.has(groupTargetRefKey(parent))) return;
    updatePolicy((prev) => ({
      ...prev,
      placements: [...prev.placements, { parent, position: { kind: "first" } }],
    }));
    setNewParentEncoded("");
  };

  return (
    <div className="flex flex-col gap-6 pb-8">
      <PageHeader
        title={
          mode === "create" ? t("policies.detail.createTitle") : t("policies.detail.editTitle")
        }
        leading={
          <Button
            size="sm"
            variant="ghost"
            className="-ml-1.5 gap-1 pr-2 pl-1.5"
            disabled={applying}
            onClick={onCancel}
          >
            <Icon icon={ArrowLeft} />
            {t("policies.detail.back")}
          </Button>
        }
        actions={
          <ToolbarGroup>
            {mode === "edit" && onDelete && (
              <Button
                size="sm"
                variant="ghost"
                className="text-danger"
                disabled={applying}
                onClick={() => setConfirmDeleteOpen(true)}
              >
                <Icon icon={Trash2} size="xs" />
                {t("policies.detail.delete")}
              </Button>
            )}
            <Button size="sm" variant="ghost" disabled={applying} onClick={onCancel}>
              {t("ui.cancel")}
            </Button>
            <Button
              size="sm"
              variant="primary"
              disabled={applying || externalChanged || Boolean(firstBlockingError)}
              onClick={() => void onSave(candidateOverrides)}
            >
              <Icon icon={Check} />
              {applying ? t("policies.detail.saving") : t("policies.detail.saveAndApply")}
            </Button>
          </ToolbarGroup>
        }
      />

      {externalChanged && (
        <InlineAlert
          variant="warning"
          action={
            <ToolbarGroup>
              <Button size="xs" variant="secondary" onClick={reloadFromBase}>
                {t("policies.conflict.reload")}
              </Button>
              <Button size="xs" variant="ghost" onClick={keepLocalEdits}>
                {t("policies.conflict.keep")}
              </Button>
            </ToolbarGroup>
          }
        >
          {t("policies.conflict.message")}
        </InlineAlert>
      )}

      {unmappedBlockingError && <InlineAlert variant="error">{unmappedBlockingError}</InlineAlert>}

      <section className="space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <SectionLabel>{t("policies.detail.nameLabel")}</SectionLabel>
          {mode === "create" && (
            <div className="flex flex-wrap items-center gap-1">
              <span className="text-caption text-fg-muted">{t("policies.detail.quickFill")}:</span>
              {SCENARIO_PRESETS.map((preset) => (
                <Button
                  key={preset.id}
                  size="xs"
                  variant="ghost"
                  onClick={() => applyScenarioPreset(preset.id)}
                >
                  {t(preset.shortLabelKey)}
                </Button>
              ))}
              <Button size="xs" variant="ghost" onClick={() => applyQuickPreset("traffic")}>
                {t("policies.templates.traffic.defaultName")}
              </Button>
              <Button size="xs" variant="ghost" onClick={() => applyQuickPreset("group")}>
                {t("policies.templates.group.defaultName")}
              </Button>
              <Button size="xs" variant="ghost" onClick={() => applyQuickScheduler("url-test")}>
                {t("policies.scheduler.urlTest")}
              </Button>
              <Button size="xs" variant="ghost" onClick={() => applyQuickScheduler("fallback")}>
                {t("policies.scheduler.fallback")}
              </Button>
            </div>
          )}
        </div>
        <div className="border-t border-line pt-3">
          <FormField error={nameError}>
            <Input
              aria-label={t("policies.detail.nameLabel")}
              value={policy.name}
              onChange={(e) => updatePolicy((prev) => ({ ...prev, name: e.target.value }))}
              placeholder={t("policies.detail.namePlaceholder")}
            />
          </FormField>
        </div>
      </section>

      <PolicyEgressSection
        policyId={policy.id}
        egress={policy.egress}
        scheduler={policy.scheduler}
        otherPolicies={otherPolicies}
        topology={topology}
        previewNodes={previewNodes}
        runtimeNodes={runtimeNodes}
        coreRunning={coreRunning}
        fieldError={fieldError}
        fieldWarning={fieldWarning}
        onChangeEgress={(next) => updatePolicy((prev) => ({ ...prev, egress: next }))}
        onChangeScheduler={(next) => updatePolicy((prev) => ({ ...prev, scheduler: next }))}
      />

      {/* Section 2: Traffic Entry (Merge groups / Pick existing rules / Custom rules) */}
      <PolicyEntrySection
        policyId={policy.id}
        policyName={policy.name}
        activeTab={entryTab}
        onChangeActiveTab={setEntryTab}
        mergedGroups={policy.mergedGroups}
        matchedRules={policy.matchedRules}
        ownedRules={ownedRules}
        otherCustomRules={otherCustomRules}
        allPolicies={otherPolicies}
        topology={topology}
        shadowing={shadowing}
        diagnostics={mergedDiagnostics}
        onChangeMergedGroups={(next) => updatePolicy((prev) => ({ ...prev, mergedGroups: next }))}
        onChangeMatchedRules={(next) => updatePolicy((prev) => ({ ...prev, matchedRules: next }))}
        onChangeOwnedRules={(next) => {
          onClearServerDiagnostics?.();
          setOwnedRules(next);
        }}
        onToggleReassignCustomRule={(ruleId) => {
          onClearServerDiagnostics?.();
          setReassignedCustomRuleIds((prev) => {
            const next = new Set(prev);
            if (next.has(ruleId)) next.delete(ruleId);
            else next.add(ruleId);
            return next;
          });
        }}
        reassignedCustomRuleIds={reassignedCustomRuleIds}
      />

      <section className="border-t border-line pt-3">
        <div className="flex items-center justify-between gap-2">
          <Button
            size="xs"
            variant="ghost"
            className="-ml-2"
            onClick={() => setAdvancedPlacementOpen((prev) => !prev)}
          >
            <Icon icon={showAdvancedPlacement ? ChevronDown : ChevronRight} size="xs" />
            {t("policies.detail.entry.advancedPlacementTitle")}
          </Button>
          {policy.placements.length > 0 && (
            <Badge variant="neutral" mono>
              {policy.placements.length}
            </Badge>
          )}
        </div>

        {showAdvancedPlacement && (
          <div className="mt-3 space-y-2.5">
            {placementError && <p className="text-caption text-danger">{placementError}</p>}
            {fieldWarning("placements") && (
              <p className="text-caption text-warning">{fieldWarning("placements")}</p>
            )}

            {policy.placements.length === 0 ? (
              <EmptyState className="border-y border-line py-8">
                {t("policies.detail.entry.placementListEmpty")}
              </EmptyState>
            ) : (
              <div className="divide-y divide-line border-y border-line">
                {policy.placements.map((pl: Placement, idx: number) => {
                  const label = describeTargetLabel(
                    pl.parent,
                    topology,
                    candidateOverrides.policies
                  );
                  const posVal = placementPositionValue(pl.position);
                  return (
                    <div
                      key={groupTargetRefKey(pl.parent)}
                      className="flex flex-wrap items-center justify-between gap-2 py-2"
                    >
                      <span className="truncate text-xs font-medium text-fg">{label}</span>
                      <div className="flex shrink-0 items-center gap-1.5">
                        <Select
                          size="xs"
                          aria-label={t("policies.detail.usage.positionLabel")}
                          value={posVal}
                          onChange={(e) => {
                            const kind: PlacementPosition["kind"] =
                              e.target.value === "last" ? "last" : "first";
                            updatePolicy((prev) => ({
                              ...prev,
                              placements: prev.placements.map((item, i) =>
                                i === idx ? { ...item, position: { kind } } : item
                              ),
                            }));
                          }}
                        >
                          {pl.position.kind === "index" && (
                            <option value="index" disabled>
                              {t("policies.detail.usage.positionIndex", {
                                index: pl.position.index,
                              })}
                            </option>
                          )}
                          <option value="first">{t("policies.detail.usage.positionFirst")}</option>
                          <option value="last">{t("policies.detail.usage.positionLast")}</option>
                        </Select>
                        <Button
                          size="icon-xs"
                          variant="ghost"
                          aria-label={t("policies.detail.egress.removeNodeAria", { name: label })}
                          onClick={() =>
                            updatePolicy((prev) => ({
                              ...prev,
                              placements: prev.placements.filter((_, i) => i !== idx),
                            }))
                          }
                        >
                          <Icon icon={X} size="xs" />
                        </Button>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}

            {addableParentOptions.length > 0 && (
              <div className="flex items-center gap-2">
                <Select
                  size="sm"
                  aria-label={t("policies.detail.entry.addPlacementParent")}
                  value={newParentEncoded}
                  onChange={(e) => setNewParentEncoded(e.target.value)}
                  className="flex-1"
                >
                  <option value="">{t("policies.detail.entry.addPlacementParent")}</option>
                  {addableParentOptions.map((opt) => (
                    <option key={encodeJson(opt.ref)} value={encodeJson(opt.ref)}>
                      {opt.label}
                    </option>
                  ))}
                </Select>
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={!newParentEncoded}
                  onClick={handleAddPlacement}
                >
                  <Icon icon={Plus} size="xs" />
                  {t("policies.detail.egress.addToken")}
                </Button>
              </div>
            )}
          </div>
        )}
      </section>

      {mode === "edit" && onDelete && (
        <DeletePolicyDialog
          policy={confirmDeleteOpen ? policy : null}
          overrides={baseOverrides}
          onCancel={() => setConfirmDeleteOpen(false)}
          onConfirm={(policyId) => {
            setConfirmDeleteOpen(false);
            void onDelete(policyId);
          }}
        />
      )}
    </div>
  );
}
