import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { RefreshCw, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  DrawerSection,
  DrawerSections,
  EmptyState,
  FormField,
  Icon,
  InlineAlert,
  Input,
  ListGroup,
  ListRow,
  Num,
  RightDrawer,
  Switch,
} from "@/components/ui";
import { cn } from "@/lib/cn";
import { createRuleId, type PolicyDraftCommand } from "@/lib/policyDraft";
import { ruleTargetLabel, validateRuleCondition } from "@/lib/ruleMatching";
import { describeCondition, resolveCompiledTargetName } from "@/lib/ruleRuntime";
import { listRunningApps } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { Policy, PolicyTopology, Rule, RunningAppInfo, TargetRef } from "@/types/vanta";
import { RuleTargetSelect } from "./RuleTargetSelect";

export interface AppSplitRoutingDrawerProps {
  open: boolean;
  draftRules: readonly Rule[];
  policies: readonly Policy[];
  topology: PolicyTopology | null;
  coreRunning: boolean;
  onDispatch: (cmd: PolicyDraftCommand) => void;
  onClose: () => void;
}

const DIRECT_TARGET: TargetRef = { kind: "builtin", name: "DIRECT" };

function resolveDefaultProxyTarget(topology: PolicyTopology | null): TargetRef | null {
  if (topology?.mainGroup?.trim()) {
    return { kind: "mainGroup" };
  }
  const firstSource = topology?.sources[0];
  if (firstSource?.exitGroup?.trim()) {
    return { kind: "profileDefault", profileId: firstSource.profileId };
  }
  return null;
}

export function AppSplitRoutingDrawer({
  open,
  draftRules,
  policies,
  topology,
  coreRunning,
  onDispatch,
  onClose,
}: AppSplitRoutingDrawerProps) {
  const { t } = useTranslation();
  const findProcessMode = useAppStore((s) => s.findProcessMode);
  const openSettingsSection = useAppStore((s) => s.openSettingsSection);

  const [runningApps, setRunningApps] = useState<RunningAppInfo[]>([]);
  const [appsLoading, setAppsLoading] = useState(false);
  const [appsLoaded, setAppsLoaded] = useState(false);
  const [appsError, setAppsError] = useState<string | null>(null);

  const [manualName, setManualName] = useState("");
  const [manualTarget, setManualTarget] = useState<TargetRef | null>(DIRECT_TARGET);
  const [manualError, setManualError] = useState<string | null>(null);

  const appsSeqRef = useRef(0);
  const mountedRef = useRef(true);
  const manualInputId = useId();
  const manualTargetId = useId();

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      appsSeqRef.current += 1;
    };
  }, []);

  const refreshRunningApps = useCallback(async () => {
    const seq = ++appsSeqRef.current;
    setAppsLoading(true);
    setAppsError(null);
    try {
      const items = await listRunningApps();
      if (!mountedRef.current || seq !== appsSeqRef.current) return;
      setRunningApps(items);
    } catch (err) {
      if (!mountedRef.current || seq !== appsSeqRef.current) return;
      const message = err instanceof Error ? err.message : String(err);
      setAppsError(message || t("rules.appSplit.loadAppsError"));
    } finally {
      if (mountedRef.current && seq === appsSeqRef.current) {
        setAppsLoading(false);
        setAppsLoaded(true);
      }
    }
  }, [t]);

  useEffect(() => {
    if (!open || !coreRunning) {
      appsSeqRef.current += 1;
      setAppsLoading(false);
      setAppsLoaded(false);
      setRunningApps([]);
      setAppsError(null);
      if (!open) {
        setManualName("");
        setManualTarget(DIRECT_TARGET);
        setManualError(null);
      }
      return;
    }
    void refreshRunningApps();
  }, [open, coreRunning, refreshRunningApps]);

  const configuredAppRules = useMemo(
    () =>
      draftRules
        .map((rule) => {
          const parsed = describeCondition(rule.condition);
          return {
            rule,
            ruleType: parsed.type.trim().toUpperCase(),
            payload: parsed.payload.trim(),
          };
        })
        .filter((item) => item.ruleType === "PROCESS-NAME" || item.ruleType === "PROCESS-PATH"),
    [draftRules]
  );

  const configuredProcessNames = useMemo(() => {
    const names = new Set<string>();
    for (const item of configuredAppRules) {
      if (item.ruleType === "PROCESS-NAME" && item.payload) {
        names.add(item.payload.toLowerCase());
      }
    }
    return names;
  }, [configuredAppRules]);

  const availableRunningApps = useMemo(
    () =>
      runningApps.filter(
        (app) => !configuredProcessNames.has(app.processName.trim().toLowerCase())
      ),
    [runningApps, configuredProcessNames]
  );

  const proxyTarget = useMemo(() => resolveDefaultProxyTarget(topology), [topology]);

  const dispatchAddProcessRule = (processName: string, target: TargetRef) => {
    onDispatch({
      type: "addRule",
      rule: {
        id: createRuleId(),
        condition: `PROCESS-NAME,${processName}`,
        target,
        modifiers: [],
        enabled: true,
      },
      prepend: true,
    });
  };

  const handleQuickAddApp = (processName: string, target: TargetRef) => {
    const trimmed = processName.trim();
    if (!trimmed) return;
    const resolvedTarget = resolveCompiledTargetName(target, topology, policies);
    if (!resolvedTarget) return;
    const conditionError = validateRuleCondition("PROCESS-NAME", trimmed, resolvedTarget);
    if (conditionError) {
      setAppsError(t("rules.appSplit.errors.invalidProcess"));
      return;
    }
    dispatchAddProcessRule(trimmed, target);
  };

  const handleManualSubmit = (event: React.FormEvent) => {
    event.preventDefault();
    const trimmed = manualName.trim();
    if (!trimmed) {
      setManualError(t("rules.appSplit.errors.emptyName"));
      return;
    }
    const resolvedTarget = resolveCompiledTargetName(manualTarget, topology, policies);
    if (!manualTarget || !resolvedTarget) {
      setManualError(t("rules.appSplit.errors.missingTarget"));
      return;
    }
    const validationError = validateRuleCondition("PROCESS-NAME", trimmed, resolvedTarget);
    if (validationError) {
      setManualError(t(`rules.addRule.errors.${validationError}`));
      return;
    }

    const lower = trimmed.toLowerCase();
    const existing = draftRules.find((rule) => {
      const parsed = describeCondition(rule.condition);
      return (
        parsed.type.trim().toUpperCase() === "PROCESS-NAME" &&
        parsed.payload.trim().toLowerCase() === lower
      );
    });

    if (existing) {
      if (existing.target.kind === "policy") {
        setManualError(t("rules.appSplit.errors.policyOwnedDuplicate"));
        return;
      }
      onDispatch({
        type: "updateRule",
        id: existing.id,
        patch: { target: manualTarget, enabled: true },
      });
    } else {
      dispatchAddProcessRule(trimmed, manualTarget);
    }

    setManualName("");
    setManualError(null);
  };

  function renderRunningAppsContent() {
    if (!coreRunning) {
      return <InlineAlert variant="info">{t("rules.appSplit.coreStoppedHint")}</InlineAlert>;
    }
    if (appsError) {
      return (
        <InlineAlert
          variant="warning"
          action={
            <Button size="xs" variant="secondary" onClick={() => void refreshRunningApps()}>
              {t("rules.profile.retry")}
            </Button>
          }
        >
          {appsError}
        </InlineAlert>
      );
    }
    if (appsLoading && !appsLoaded) {
      return <EmptyState className="py-6">{t("rules.appSplit.loadingApps")}</EmptyState>;
    }
    if (availableRunningApps.length === 0) {
      return (
        <EmptyState className="py-6">
          {runningApps.length > 0
            ? t("rules.appSplit.allRunningConfigured")
            : t("rules.appSplit.noRunningApps")}
        </EmptyState>
      );
    }
    return (
      <ListGroup>
        {availableRunningApps.map((app) => {
          const trimmedProcess = app.processName.trim();
          const invalidProcess =
            !trimmedProcess ||
            validateRuleCondition("PROCESS-NAME", trimmedProcess, "DIRECT") !== null;
          const invalidTitle = invalidProcess
            ? t("rules.appSplit.errors.invalidProcess")
            : undefined;

          return (
            <ListRow key={app.processName} dense hoverable>
              <div className="flex min-w-0 flex-1 items-center gap-2">
                <Num className="truncate text-xs font-medium text-fg">{app.processName}</Num>
                <Num className="shrink-0 text-caption text-fg-muted">
                  {t("rules.appSplit.connectionCount", { count: app.connectionCount })}
                </Num>
              </div>
              <div className="flex shrink-0 items-center gap-1.5 pr-1">
                <Button
                  size="xs"
                  variant="secondary"
                  disabled={invalidProcess}
                  title={invalidTitle}
                  onClick={() => handleQuickAddApp(app.processName, DIRECT_TARGET)}
                >
                  {t("rules.appSplit.quickDirect")}
                </Button>
                <Button
                  size="xs"
                  variant="secondary"
                  disabled={!proxyTarget || invalidProcess}
                  title={invalidTitle}
                  onClick={() => {
                    if (proxyTarget) handleQuickAddApp(app.processName, proxyTarget);
                  }}
                >
                  {t("rules.appSplit.quickProxy")}
                </Button>
              </div>
            </ListRow>
          );
        })}
      </ListGroup>
    );
  }

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("rules.appSplit.title")}
      subtitle={t("rules.appSplit.subtitle")}
      closeLabel={t("rules.appSplit.closeLabel")}
      className="max-w-xl"
      footer={
        <Button size="sm" variant="secondary" onClick={onClose}>
          {t("ui.close")}
        </Button>
      }
    >
      <DrawerSections>
        {findProcessMode === "off" && (
          <InlineAlert
            variant="warning"
            action={
              <Button
                size="xs"
                variant="secondary"
                onClick={() => {
                  onClose();
                  openSettingsSection("find-process-mode");
                }}
              >
                {t("rules.appSplit.openProcessSettings")}
              </Button>
            }
          >
            {t("rules.appSplit.findProcessOffWarning")}
          </InlineAlert>
        )}

        <DrawerSection
          title={t("rules.appSplit.configuredTitle")}
          badge={
            <Badge variant="neutral" mono>
              {configuredAppRules.length}
            </Badge>
          }
        >
          {configuredAppRules.length === 0 ? (
            <EmptyState className="py-6">{t("rules.appSplit.configuredEmpty")}</EmptyState>
          ) : (
            <ListGroup>
              {configuredAppRules.map(({ rule, ruleType, payload }) => {
                const isPolicyOwned = rule.target.kind === "policy";
                const resolvedTarget =
                  resolveCompiledTargetName(rule.target, topology, policies) ||
                  ruleTargetLabel(rule.target, topology, policies);
                const appLabel = payload || rule.condition;

                return (
                  <ListRow
                    key={rule.id}
                    hoverable
                    className={cn("flex-wrap gap-3", !rule.enabled && "opacity-55")}
                  >
                    <div className="flex min-w-0 flex-1 items-center gap-2.5">
                      <Switch
                        checked={rule.enabled}
                        label={t("rules.myRules.toggleLabel")}
                        onCheckedChange={(enabled) =>
                          onDispatch({ type: "toggleRule", id: rule.id, enabled })
                        }
                      />
                      <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                        <Num className="truncate text-xs font-medium text-fg">{appLabel}</Num>
                        <Badge variant="neutral" mono>
                          {ruleType}
                        </Badge>
                      </div>
                    </div>

                    <div className="flex shrink-0 items-center gap-1.5">
                      {isPolicyOwned ? (
                        <Badge variant="neutral">{resolvedTarget}</Badge>
                      ) : (
                        <>
                          <div className="w-44">
                            <RuleTargetSelect
                              value={rule.target}
                              topology={topology}
                              policies={policies}
                              ariaLabel={t("rules.appSplit.targetAriaLabel", { app: appLabel })}
                              onChange={(next) => {
                                if (next) {
                                  onDispatch({
                                    type: "updateRule",
                                    id: rule.id,
                                    patch: { target: next },
                                  });
                                }
                              }}
                            />
                          </div>
                          <Button
                            size="icon-xs"
                            variant="ghost"
                            aria-label={t("rules.appSplit.deleteRuleAria", { app: appLabel })}
                            onClick={() => onDispatch({ type: "deleteRule", id: rule.id })}
                          >
                            <Icon icon={Trash2} className="text-danger" />
                          </Button>
                        </>
                      )}
                    </div>
                  </ListRow>
                );
              })}
            </ListGroup>
          )}
        </DrawerSection>

        <DrawerSection
          title={t("rules.appSplit.runningTitle")}
          badge={
            coreRunning ? (
              <div className="flex items-center gap-1.5">
                <Badge variant="neutral" mono>
                  {availableRunningApps.length}
                </Badge>
                <Button
                  size="xs"
                  variant="ghost"
                  disabled={appsLoading}
                  onClick={() => void refreshRunningApps()}
                >
                  <Icon icon={RefreshCw} size="xs" className={cn(appsLoading && "animate-spin")} />
                  {t("rules.appSplit.refresh")}
                </Button>
              </div>
            ) : undefined
          }
          description={t("rules.appSplit.runningDesc")}
        >
          {renderRunningAppsContent()}
        </DrawerSection>

        <DrawerSection
          title={t("rules.appSplit.manualTitle")}
          description={t("rules.appSplit.manualDesc")}
        >
          <form onSubmit={handleManualSubmit} className="space-y-3">
            <FormField
              label={t("rules.appSplit.manualNameLabel")}
              htmlFor={manualInputId}
              error={manualError}
            >
              <Input
                id={manualInputId}
                mono
                value={manualName}
                placeholder={t("rules.appSplit.manualPlaceholder")}
                onChange={(event) => {
                  setManualName(event.target.value);
                  if (manualError) setManualError(null);
                }}
              />
            </FormField>

            <FormField label={t("rules.appSplit.manualTargetLabel")} htmlFor={manualTargetId}>
              <RuleTargetSelect
                id={manualTargetId}
                value={manualTarget}
                onChange={(next) => {
                  setManualTarget(next);
                  if (manualError) setManualError(null);
                }}
                topology={topology}
                policies={policies}
                ariaLabel={t("rules.appSplit.manualTargetAria")}
              />
            </FormField>

            <div className="flex justify-end">
              <Button size="sm" variant="primary" type="submit">
                {t("rules.appSplit.addButton")}
              </Button>
            </div>
          </form>
        </DrawerSection>
      </DrawerSections>
    </RightDrawer>
  );
}
