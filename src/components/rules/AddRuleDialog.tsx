import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Loader2, RefreshCw } from "lucide-react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  FormField,
  Icon,
  InlineAlert,
  Input,
  Modal,
  ModalFooter,
  ModalHeader,
  SegmentedControl,
  Select,
  Switch,
} from "@/components/ui";
import { cn } from "@/lib/cn";
import {
  conditionFromParts,
  formatMatchedRule,
  isLocallyEvaluableRule,
  parseRuleLine,
  parseRuleLineDraft,
  validateRuleCondition,
  type RuleCandidate,
  type RuleCandidateKind,
  type RuleDraftInput,
  type RulePreflight,
} from "@/lib/ruleMatching";
import { reverseLookupChainTarget } from "@/lib/policyModel";
import { describeCondition, renderRuleLine, resolveTargetName } from "@/lib/ruleRuntime";
import {
  parseModifiersText as parseModifiers,
  RULE_TYPE_GROUPS,
  canUseRuleBuilder as canUseBuilderFor,
} from "@/components/policies/RuleConditionBuilder";
import { listRunningApps } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { Policy, PolicyTopology, RunningAppInfo, TargetRef } from "@/types/vanta";
import { RuleTargetSelect } from "./RuleTargetSelect";

type AddMode = "builder" | "raw";

export interface AddRuleInitialValues {
  type?: string;
  payload?: string;
  target?: string;
  targetRule?: TargetRef;
  /** Facts from a live connection to choose the rule condition from. */
  candidates?: RuleCandidate[];
  /** When set, the dialog modifies this existing override rule in place. */
  replaceId?: string;
}

export interface AddRuleInitialRule {
  id: string;
  condition: string;
  target: TargetRef;
  modifiers?: string[];
  note?: string;
}

export type RulePreflightCheck = (
  draft: RuleDraftInput,
  replaceId?: string
) => Promise<RulePreflight | null>;

export interface ExistingRuleMatch {
  id: string;
  target: TargetRef;
}

const CANDIDATE_LABEL_KEYS = {
  domainSuffix: "rules.addRule.candidates.domainSuffix",
  rootDomain: "rules.addRule.candidates.rootDomain",
  domain: "rules.addRule.candidates.domain",
  processPath: "rules.addRule.candidates.processPath",
  process: "rules.addRule.candidates.process",
  destinationIp: "rules.addRule.candidates.destinationIp",
  sourceIp: "rules.addRule.candidates.sourceIp",
} as const satisfies Record<RuleCandidateKind, string>;

function candidateLabel(t: TFunction, candidate: RuleCandidate): string {
  return `${t(CANDIDATE_LABEL_KEYS[candidate.kind])} · ${candidate.payload}`;
}

function initialBuilderTarget(
  initialValues: AddRuleInitialValues | undefined,
  topology: PolicyTopology | null | undefined,
  policies: readonly Policy[]
): TargetRef | null {
  if (initialValues?.targetRule) return initialValues.targetRule;
  if (initialValues?.target)
    return reverseLookupChainTarget([initialValues.target], topology, policies);
  return null;
}

export function AddRuleDialog({
  open,
  topology,
  policies = [],
  onClose,
  onAdd,
  initialValues,
  initialRule,
  preflight,
  existingRuleFor,
  closeExistingOption = false,
}: {
  open: boolean;
  topology?: PolicyTopology | null;
  policies?: readonly Policy[];
  onClose: () => void;
  onAdd: (draft: RuleDraftInput, note: string, replaceId?: string, closeExisting?: boolean) => void;
  initialValues?: AddRuleInitialValues;
  initialRule?: AddRuleInitialRule;
  preflight?: RulePreflightCheck;
  /** Resolves an override with the same condition so the dialog can modify it in place. */
  existingRuleFor?: (type: string, payload: string) => ExistingRuleMatch | null;
  /** Shows the "close existing connections" verification option (connection-originated rules). */
  closeExistingOption?: boolean;
}) {
  const { t } = useTranslation();
  const findProcessMode = useAppStore((s) => s.findProcessMode);
  const openSettingsSection = useAppStore((s) => s.openSettingsSection);
  const initialReplaceId = initialRule?.id ?? initialValues?.replaceId;
  const candidates = useMemo(() => initialValues?.candidates ?? [], [initialValues?.candidates]);
  const [addMode, setAddMode] = useState<AddMode>("builder");
  const [builderType, setBuilderType] = useState("DOMAIN-SUFFIX");
  const [builderPayload, setBuilderPayload] = useState("");
  const [builderTarget, setBuilderTarget] = useState<TargetRef | null>(null);
  const [builderExtra, setBuilderExtra] = useState("");
  const [note, setNote] = useState("");
  const [rawLine, setRawLine] = useState("");
  const [closeExisting, setCloseExisting] = useState(true);
  const [checking, setChecking] = useState(false);
  const [preflightResult, setPreflightResult] = useState<RulePreflight | null>(null);
  const [runningApps, setRunningApps] = useState<RunningAppInfo[]>([]);
  const [appsLoading, setAppsLoading] = useState(false);
  const [appsLoaded, setAppsLoaded] = useState(false);
  const [appsError, setAppsError] = useState<string | null>(null);
  const appsSeqRef = useRef(0);
  const builderPayloadRef = useRef<HTMLInputElement>(null);
  const rawLineRef = useRef<HTMLInputElement>(null);

  const isProcessRuleType = builderType === "PROCESS-NAME" || builderType === "PROCESS-PATH";
  const selectableApps = useMemo(
    () =>
      builderType === "PROCESS-PATH"
        ? runningApps.filter((app) => Boolean(app.processPath))
        : runningApps,
    [builderType, runningApps]
  );

  const refreshRunningApps = useCallback(async () => {
    const seq = ++appsSeqRef.current;
    setAppsLoading(true);
    setAppsError(null);
    try {
      const items = await listRunningApps();
      if (seq !== appsSeqRef.current) return;
      setRunningApps(items);
    } catch (err) {
      if (seq !== appsSeqRef.current) return;
      // A failed refresh must not masquerade as "no running apps".
      const message = err instanceof Error ? err.message : String(err);
      setAppsError(message || t("store.ui.loadBackendFailed"));
    } finally {
      if (seq === appsSeqRef.current) {
        setAppsLoading(false);
        setAppsLoaded(true);
      }
    }
  }, [t]);

  useEffect(() => {
    // Closing the dialog invalidates any in-flight app list request.
    if (!open) appsSeqRef.current += 1;
  }, [open]);

  useEffect(() => {
    if (!open || addMode !== "builder" || !isProcessRuleType) return;
    if (findProcessMode === "off") return;
    void refreshRunningApps();
  }, [open, addMode, isProcessRuleType, findProcessMode, refreshRunningApps]);

  useEffect(() => {
    if (!open) return;
    setBuilderExtra("");
    setNote("");
    setRawLine("");
    setCloseExisting(true);
    if (initialRule) {
      const parsed = describeCondition(initialRule.condition);
      const modifiers = initialRule.modifiers ?? [];
      setBuilderType(parsed.type || "DOMAIN-SUFFIX");
      setBuilderPayload(parsed.payload);
      setBuilderTarget(initialRule.target);
      setBuilderExtra(modifiers.join(","));
      setNote(initialRule.note ?? "");
      if (canUseBuilderFor(initialRule.condition, modifiers)) {
        setAddMode("builder");
      } else {
        setAddMode("raw");
        setRawLine(
          renderRuleLine(
            initialRule.condition,
            resolveTargetName(initialRule.target, topology, policies),
            modifiers
          )
        );
      }
      return;
    }
    setAddMode("builder");
    setBuilderType(initialValues?.type ?? candidates[0]?.type ?? "DOMAIN-SUFFIX");
    setBuilderPayload(initialValues?.payload ?? candidates[0]?.payload ?? "");
    setBuilderTarget(initialBuilderTarget(initialValues, topology, policies));
    // Reset only when the dialog opens; target options can change while typing.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  const selectedCandidateValue = useMemo(() => {
    if (candidates.length === 0) return null;
    const normalizedType = builderType.trim().toUpperCase();
    const payload = builderPayload.trim();
    const index = candidates.findIndex(
      (candidate) =>
        candidate.type.trim().toUpperCase() === normalizedType &&
        candidate.payload.trim() === payload
    );
    return index >= 0 ? String(index) : "";
  }, [candidates, builderType, builderPayload]);

  const existingMatch =
    addMode === "builder" && existingRuleFor ? existingRuleFor(builderType, builderPayload) : null;
  const replaceId = existingRuleFor ? (existingMatch?.id ?? undefined) : initialReplaceId;
  const conditionError =
    addMode === "builder"
      ? validateRuleCondition(builderType, builderPayload, "", builderExtra)
      : null;
  const builderCondition = conditionFromParts(builderType, builderPayload);
  const builderDraft = useMemo<RuleDraftInput | null>(() => {
    if (!builderTarget || !builderPayload.trim() || !builderType.trim()) return null;
    return {
      condition: builderCondition,
      target: builderTarget,
      modifiers: parseModifiers(builderExtra),
    };
  }, [builderCondition, builderTarget, builderType, builderPayload, builderExtra]);
  const rawDraft = useMemo(
    () => parseRuleLineDraft(rawLine, topology, policies),
    [rawLine, topology, policies]
  );
  const canAdd =
    addMode === "raw"
      ? rawDraft !== null
      : builderType.trim().length > 0 &&
        builderPayload.trim().length > 0 &&
        builderTarget !== null &&
        !conditionError;

  // Live local preview of where the rule would land and what could shadow it.
  useEffect(() => {
    setPreflightResult(null);
    setChecking(false);
    if (!open || addMode !== "builder" || !preflight) return;
    if (!canAdd || !builderDraft) return;
    if (!isLocallyEvaluableRule(builderType)) return;
    let cancelled = false;
    setChecking(true);
    const timer = window.setTimeout(() => {
      preflight(builderDraft, replaceId)
        .then((result) => {
          if (!cancelled) setPreflightResult(result);
        })
        .catch(() => {
          if (!cancelled) setPreflightResult(null);
        })
        .finally(() => {
          if (!cancelled) setChecking(false);
        });
    }, 180);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [open, addMode, preflight, canAdd, builderDraft, builderType, replaceId]);

  // Both panes stay mounted so the dialog keeps the size of its tallest state.
  // Move focus to the active pane's primary field instead of relying on autoFocus.
  useLayoutEffect(() => {
    if (!open) return;
    const field = addMode === "raw" ? rawLineRef.current : builderPayloadRef.current;
    field?.focus();
  }, [open, addMode]);

  const shadowed = preflightResult?.shadowedBy != null;
  const submitDisabled = !canAdd || checking || (addMode === "builder" && shadowed);

  const handleModeChange = (nextMode: AddMode) => {
    if (nextMode === addMode) return;
    if (nextMode === "raw") {
      const targetName = builderTarget ? resolveTargetName(builderTarget, topology, policies) : "";
      if (builderType.trim() && builderPayload.trim() && targetName) {
        setRawLine(renderRuleLine(builderCondition, targetName, parseModifiers(builderExtra)));
      }
    } else if (nextMode === "builder" && rawLine.trim()) {
      const parsed = parseRuleLine(rawLine, topology, policies);
      if (parsed) {
        const condition = describeCondition(parsed.condition);
        setBuilderType(condition.type || "DOMAIN-SUFFIX");
        setBuilderPayload(condition.payload);
        setBuilderTarget(parsed.target);
        setBuilderExtra(parsed.modifiers.join(","));
      }
    }
    setAddMode(nextMode);
  };

  const submit = () => {
    if (submitDisabled) return;
    const draft = addMode === "raw" ? rawDraft : builderDraft;
    if (!draft) return;
    onAdd(draft, note.trim(), replaceId, closeExisting);
    onClose();
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      ariaLabel={t("rules.addRule.ariaLabel")}
      className="flex max-h-[86vh] w-full max-w-xl flex-col overflow-hidden"
    >
      <ModalHeader
        title={t(replaceId ? "rules.addRule.modifyTitle" : "rules.addRule.title")}
        onClose={onClose}
      />

      <div className="min-h-0 overflow-y-auto p-5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <SegmentedControl<AddMode>
            value={addMode}
            options={[
              { id: "builder", label: t("rules.addRule.mode.builder") },
              { id: "raw", label: t("rules.addRule.mode.raw") },
            ]}
            onChange={handleModeChange}
            ariaLabel={t("rules.addRule.modeAriaLabel")}
          />
          <span className="text-caption text-fg-muted">
            {t(replaceId ? "rules.addRule.modifyHint" : "rules.addRule.priorityHint")}
          </span>
        </div>

        <div className="mt-4 grid">
          <div
            aria-hidden={addMode !== "builder"}
            inert={addMode !== "builder"}
            className={cn(
              "col-start-1 row-start-1 grid grid-cols-1 gap-3 sm:grid-cols-2",
              addMode !== "builder" && "invisible"
            )}
          >
            {candidates.length > 0 && (
              <FormField label={t("rules.addRule.candidateLabel")} className="sm:col-span-2">
                <Select
                  aria-label={t("rules.addRule.candidateLabel")}
                  value={selectedCandidateValue ?? ""}
                  onChange={(event) => {
                    const index = Number(event.target.value);
                    const candidate = Number.isInteger(index) ? candidates[index] : undefined;
                    if (!candidate) return;
                    setBuilderType(candidate.type);
                    setBuilderPayload(candidate.payload);
                    const existing = existingRuleFor?.(candidate.type, candidate.payload);
                    if (existing) setBuilderTarget(existing.target);
                  }}
                >
                  {selectedCandidateValue === "" && (
                    <option value="">{t("rules.addRule.candidateCustom")}</option>
                  )}
                  {candidates.map((candidate, index) => (
                    <option key={`${candidate.kind}-${index}`} value={String(index)}>
                      {candidateLabel(t, candidate)}
                    </option>
                  ))}
                </Select>
              </FormField>
            )}
            <FormField label={t("rules.addRule.typeLabel")}>
              <Select
                aria-label={t("rules.addRule.typeLabel")}
                value={builderType}
                onChange={(event) => setBuilderType(event.target.value)}
                mono
              >
                {RULE_TYPE_GROUPS.map((group) => (
                  <optgroup key={group.labelKey} label={t(group.labelKey)}>
                    {group.types.map((type) => (
                      <option key={type} value={type}>
                        {type}
                      </option>
                    ))}
                  </optgroup>
                ))}
              </Select>
            </FormField>
            <FormField label={t("rules.addRule.targetLabel")}>
              <RuleTargetSelect
                value={builderTarget}
                onChange={setBuilderTarget}
                topology={topology}
                policies={policies}
                allowEmpty
                ariaLabel={t("rules.addRule.targetAriaLabel")}
                placeholder={t("rules.addRule.targetPlaceholder")}
              />
            </FormField>
            <FormField label={t("rules.addRule.payloadLabel")} className="sm:col-span-2">
              <Input
                ref={builderPayloadRef}
                value={builderPayload}
                onChange={(event) => setBuilderPayload(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && !submitDisabled) submit();
                }}
                placeholder={t("rules.addRule.payloadPlaceholder")}
                mono
              />
            </FormField>
            {isProcessRuleType && (
              <div className="space-y-2 sm:col-span-2">
                {findProcessMode === "off" ? (
                  <InlineAlert variant="warning">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span>{t("rules.addRule.processPicker.disabledWarning")}</span>
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() => {
                          onClose();
                          openSettingsSection("find-process-mode");
                        }}
                      >
                        {t("rules.addRule.processPicker.openSettings")}
                      </Button>
                    </div>
                  </InlineAlert>
                ) : (
                  <div className="rounded-md border border-line bg-subtle/30 p-2.5">
                    <div className="mb-2 flex items-center justify-between gap-2">
                      <span className="text-caption font-medium text-fg-secondary">
                        {t("rules.addRule.processPicker.title")}
                      </span>
                      <Button
                        size="sm"
                        variant="ghost"
                        disabled={appsLoading}
                        onClick={() => void refreshRunningApps()}
                      >
                        <Icon
                          icon={appsLoading ? Loader2 : RefreshCw}
                          size="xs"
                          className={appsLoading ? "animate-spin" : undefined}
                        />
                        {t("rules.addRule.processPicker.refresh")}
                      </Button>
                    </div>
                    {appsError && (
                      <InlineAlert variant="warning" className="mb-2">
                        {appsError}
                      </InlineAlert>
                    )}
                    {selectableApps.length > 0 ? (
                      <div className="flex max-h-32 flex-wrap gap-1.5 overflow-y-auto">
                        {selectableApps.map((app) => {
                          const processPath = app.processPath;
                          const targetValue =
                            builderType === "PROCESS-PATH" && processPath
                              ? processPath
                              : app.processName;
                          const selected = builderPayload.trim() === targetValue;
                          return (
                            <Button
                              key={`${app.processName}-${processPath ?? ""}`}
                              size="sm"
                              variant={selected ? "primary" : "secondary"}
                              className="max-w-full"
                              title={processPath ?? app.processName}
                              onClick={() => setBuilderPayload(targetValue)}
                            >
                              <span className="truncate">{app.processName}</span>
                              <Badge variant="neutral">{app.connectionCount}</Badge>
                            </Button>
                          );
                        })}
                      </div>
                    ) : appsLoaded && !appsLoading && !appsError ? (
                      <p className="text-caption text-fg-muted">
                        {t("rules.addRule.processPicker.empty")}
                      </p>
                    ) : null}
                  </div>
                )}
              </div>
            )}
            <FormField label={t("rules.addRule.extraLabel")} className="sm:col-span-2">
              <Input
                value={builderExtra}
                onChange={(event) => setBuilderExtra(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && !submitDisabled) submit();
                }}
                placeholder={t("rules.addRule.extraPlaceholder")}
                mono
              />
            </FormField>
          </div>
          <div
            aria-hidden={addMode !== "raw"}
            inert={addMode !== "raw"}
            className={cn("col-start-1 row-start-1", addMode !== "raw" && "invisible")}
          >
            <FormField label={t("rules.addRule.rawLabel")} hint={t("rules.addRule.rawHint")}>
              <Input
                ref={rawLineRef}
                value={rawLine}
                onChange={(event) => setRawLine(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && !submitDisabled) submit();
                }}
                placeholder="AND,((DOMAIN,a.com),(NETWORK,UDP)),REJECT"
                mono
              />
            </FormField>
            {rawLine.trim() && !rawDraft && (
              <p role="alert" className="mt-2 text-caption text-danger">
                {t("rules.addRule.errors.rawInvalid")}
              </p>
            )}
          </div>
        </div>

        {conditionError && (
          <p role="alert" className="mt-2 text-caption text-danger">
            {t(`rules.addRule.errors.${conditionError}`)}
          </p>
        )}

        {addMode === "builder" && !conditionError && preflight && (
          <div className="mt-2">
            <PreflightStatus
              t={t}
              evaluable={isLocallyEvaluableRule(builderType)}
              checking={checking}
              result={preflightResult}
            />
          </div>
        )}

        <FormField label={t("rules.addRule.noteLabel")} className="mt-3">
          <Input
            value={note}
            onChange={(event) => setNote(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !submitDisabled) submit();
            }}
            placeholder={t("rules.addRule.notePlaceholder")}
          />
        </FormField>

        {closeExistingOption && (
          <div className="mt-4 flex items-start justify-between gap-3 border-t border-line pt-3">
            <div className="min-w-0">
              <div className="text-xs text-fg">{t("rules.addRule.closeExistingLabel")}</div>
              <p className="mt-0.5 text-caption leading-relaxed text-fg-muted">
                {t("rules.addRule.closeExistingHint")}
              </p>
            </div>
            <Switch
              checked={closeExisting}
              onCheckedChange={setCloseExisting}
              label={t("rules.addRule.closeExistingLabel")}
            />
          </div>
        )}
      </div>

      <ModalFooter>
        <Button variant="secondary" onClick={onClose}>
          {t("rules.addRule.cancel")}
        </Button>
        <Button variant="primary" disabled={submitDisabled} onClick={submit}>
          {t(replaceId ? "rules.addRule.saveModify" : "rules.addRule.submit")}
        </Button>
      </ModalFooter>
    </Modal>
  );
}

function PreflightStatus({
  t,
  evaluable,
  checking,
  result,
}: {
  t: TFunction;
  evaluable: boolean;
  checking: boolean;
  result: RulePreflight | null;
}) {
  if (!evaluable) {
    return <InlineAlert variant="warning">{t("rules.addRule.preflight.runtimeOnly")}</InlineAlert>;
  }
  if (checking) {
    return (
      <span className="flex items-center gap-1.5 text-caption text-fg-muted">
        <Icon icon={Loader2} size="xs" className="animate-spin motion-reduce:animate-none" />
        {t("rules.addRule.preflight.checking")}
      </span>
    );
  }
  return result ? <PreflightFeedback t={t} result={result} /> : null;
}

function PreflightFeedback({ t, result }: { t: TFunction; result: RulePreflight }) {
  if (result.shadowedBy) {
    const match = result.shadowedBy;
    return (
      <InlineAlert variant="error">
        {t("rules.addRule.preflight.shadowed", {
          position: match.position,
          rule: formatMatchedRule({
            type: match.ruleType,
            payload: match.payload,
            target: match.target,
          }),
        })}
      </InlineAlert>
    );
  }
  if (!result.verifiable) {
    return <InlineAlert variant="warning">{t("rules.addRule.preflight.unverifiable")}</InlineAlert>;
  }
  if (result.approximate) {
    return (
      <InlineAlert variant="warning">
        {t("rules.addRule.preflight.approximate", { count: result.skippedUnsupported })}
      </InlineAlert>
    );
  }
  if (result.expectedPosition) {
    return (
      <span className="text-caption text-fg-muted">
        {t("rules.addRule.preflight.position", { position: result.expectedPosition })}
      </span>
    );
  }
  return null;
}
