import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Loader2,
  Plus,
  RotateCcw,
  Search,
  Undo2,
  XCircle,
  type LucideIcon,
} from "lucide-react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { Button, Icon, InlineAlert, Num, RightDrawer } from "@/components/ui";
import {
  AddRuleDialog,
  type AddRuleInitialValues,
  type ExistingRuleMatch,
} from "@/components/rules/AddRuleDialog";
import { formatBytes, formatRelativeTime } from "@/lib/format";
import { createRuleId } from "@/lib/policyDraft";
import { reverseLookupChainTarget } from "@/lib/policyModel";
import {
  buildDraftRules,
  buildRuleCandidates,
  combinePreflight,
  findMatchingOverrideRule,
  formatMatchedRule,
  hostRuleCondition,
  probeHostForRule,
  processRuleCondition,
  type RuleDraftInput,
  type RulePreflight,
} from "@/lib/ruleMatching";
import { describeCondition } from "@/lib/ruleRuntime";
import { testRuleMatchPreflight, verifyRuleEffect } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type {
  ConnectionItem,
  Rule,
  RuleVerifyReport,
  RuleVerifyStatus,
  TargetRef,
} from "@/types/vanta";

interface RuleCondition {
  type: string;
  payload: string;
}

function sameCondition(candidate: RuleCondition, target: RuleCondition): boolean {
  return (
    candidate.type.trim().toUpperCase() === target.type.trim().toUpperCase() &&
    candidate.payload.trim().toLowerCase() === target.payload.trim().toLowerCase()
  );
}

interface DetailRow {
  key: string;
  label: string;
  value: string;
  condition: RuleCondition | null;
}

function buildDetailRows(conn: ConnectionItem, t: TFunction): DetailRow[] {
  return [
    {
      key: "host",
      label: t("connections.detail.fields.host"),
      value: conn.host,
      condition: hostRuleCondition(conn.host),
    },
    {
      key: "source",
      label: t("connections.detail.fields.source"),
      value: conn.sourceIP,
      condition: hostRuleCondition(conn.sourceIP, { source: true }),
    },
    {
      key: "destinationIp",
      label: t("connections.detail.fields.destinationIp"),
      value: conn.destinationIP,
      condition: hostRuleCondition(conn.destinationIP),
    },
    {
      key: "protocol",
      label: t("connections.detail.fields.protocol"),
      value: `${conn.network.toUpperCase()} / ${conn.type}`,
      condition: null,
    },
    {
      key: "rule",
      label: t("connections.detail.fields.rule"),
      value: `${conn.rule}${conn.rulePayload ? ` (${conn.rulePayload})` : ""}`,
      condition: null,
    },
    {
      key: "chain",
      label: t("connections.detail.fields.chain"),
      value: conn.chains.join(" ← "),
      condition: null,
    },
    {
      key: "process",
      label: t("connections.detail.fields.process"),
      value: conn.process || "—",
      condition: processRuleCondition(conn),
    },
    {
      key: "traffic",
      label: t("connections.detail.fields.traffic"),
      value: `${formatBytes(conn.upload)} / ${formatBytes(conn.download)}`,
      condition: null,
    },
    {
      key: "established",
      label: t("connections.detail.fields.established"),
      value: formatRelativeTime(conn.startTime),
      condition: null,
    },
  ];
}

interface VerificationState {
  ruleId: string;
  draft: RuleDraftInput;
  probeHost?: string;
  closeExisting: boolean;
  previousRule: Rule | null;
  status: "running" | "done" | "failed";
  report: RuleVerifyReport | null;
  error?: string;
}

export function ConnectionDetailDrawer({
  connection,
  onClose,
}: {
  connection: ConnectionItem | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const policySaved = useAppStore((s) => s.policySaved);
  const policyDraft = useAppStore((s) => s.policyDraft);
  const policyWorkspace = useAppStore((s) => s.policyWorkspace);
  const loadPolicyWorkspace = useAppStore((s) => s.loadPolicyWorkspace);
  const applyExternalOverrides = useAppStore((s) => s.applyExternalOverrides);
  const openTargetDiagnostics = useAppStore((s) => s.openTargetDiagnostics);
  // Live view of the same connection: the drawer must not show a frozen snapshot
  // while the row keeps updating (speed, matched rule, chain).
  const connectionId = connection?.id;
  const liveConnection = useAppStore((s) =>
    connectionId ? s.connections.find((item) => item.id === connectionId) : undefined
  );
  const conn = liveConnection ?? connection;
  const [ruleDialogOpen, setRuleDialogOpen] = useState(false);
  const [preferredCondition, setPreferredCondition] = useState<RuleCondition | null>(null);
  const [verification, setVerification] = useState<VerificationState | null>(null);

  useEffect(() => {
    setRuleDialogOpen(false);
    setPreferredCondition(null);
    setVerification(null);
  }, [connectionId]);

  useEffect(() => {
    if (!ruleDialogOpen) return;
    void loadPolicyWorkspace();
  }, [ruleDialogOpen, loadPolicyWorkspace]);

  const topology = policyWorkspace?.topology ?? null;
  const mergedPolicies = useMemo(() => {
    const map = new Map(policySaved.policies.map((p) => [p.id, p]));
    for (const p of policyDraft.policies) map.set(p.id, p);
    return [...map.values()];
  }, [policySaved.policies, policyDraft.policies]);

  const candidates = useMemo(() => (conn ? buildRuleCandidates(conn) : []), [conn]);

  // A field-level entry puts its own condition first so the dialog opens on it.
  const orderedCandidates = useMemo(() => {
    if (!preferredCondition) return candidates;
    const index = candidates.findIndex((candidate) => sameCondition(candidate, preferredCondition));
    if (index <= 0) return candidates;
    return [candidates[index], ...candidates.slice(0, index), ...candidates.slice(index + 1)];
  }, [candidates, preferredCondition]);

  const existingForFirst = useMemo(
    () =>
      orderedCandidates[0]
        ? findMatchingOverrideRule(
            policySaved.rules,
            orderedCandidates[0].type,
            orderedCandidates[0].payload
          )
        : null,
    [orderedCandidates, policySaved.rules]
  );

  const preferredTarget = useMemo<TargetRef | undefined>(() => {
    if (existingForFirst) return existingForFirst.target;
    if (!conn?.chains?.length) return undefined;
    return reverseLookupChainTarget(conn.chains, topology, mergedPolicies);
  }, [existingForFirst, conn?.chains, topology, mergedPolicies]);

  const initialValues = useMemo<AddRuleInitialValues | undefined>(() => {
    if (!conn || orderedCandidates.length === 0) return undefined;
    const first = orderedCandidates[0];
    return {
      type: first.type,
      payload: first.payload,
      targetRule: preferredTarget,
      candidates: orderedCandidates,
    };
  }, [conn, orderedCandidates, preferredTarget]);

  const openRuleDialog = (condition?: RuleCondition | null) => {
    setPreferredCondition(condition ?? null);
    setRuleDialogOpen(true);
  };

  const closeRuleDialog = () => {
    setRuleDialogOpen(false);
    setPreferredCondition(null);
  };

  const existingRuleFor = useCallback(
    (type: string, payload: string): ExistingRuleMatch | null => {
      const match = findMatchingOverrideRule(policySaved.rules, type, payload);
      return match ? { id: match.id, target: match.target } : null;
    },
    [policySaved.rules]
  );

  const checkRule = useCallback(
    async (draft: RuleDraftInput): Promise<RulePreflight | null> => {
      const parsed = describeCondition(draft.condition);
      const input = probeHostForRule(parsed.type, parsed.payload, conn?.host);
      if (!input) {
        return {
          expectedPosition: null,
          shadowedBy: null,
          approximate: true,
          skippedUnsupported: 0,
          verifiable: false,
        };
      }
      const existing = findMatchingOverrideRule(policySaved.rules, parsed.type, parsed.payload);
      const ownId = existing?.id ?? "rule-pending01";
      const ownDraft: Rule[] = [
        {
          id: ownId,
          condition: draft.condition,
          target: draft.target,
          modifiers: draft.modifiers,
          enabled: true,
        },
      ];
      const fullDraft = buildDraftRules(policySaved.rules, draft, {
        replaceId: existing?.id,
        newId: ownId,
      });
      const pair = await testRuleMatchPreflight(input, ownDraft[0], fullDraft);
      if (!pair) return null;
      return combinePreflight(pair.own, pair.full, ownId);
    },
    [conn?.host, policySaved.rules]
  );

  const handleAdd = async (
    draft: RuleDraftInput,
    note: string,
    replaceId?: string,
    closeExisting = true
  ) => {
    const previousRule = replaceId
      ? (policySaved.rules.find((rule) => rule.id === replaceId) ?? null)
      : null;
    const ruleId = previousRule?.id ?? createRuleId();
    const nextOverrides = {
      version: 2 as const,
      policies: policySaved.policies,
      rules: buildDraftRules(policySaved.rules, draft, {
        replaceId: previousRule?.id,
        newId: ruleId,
        note,
      }),
    };
    const parsed = describeCondition(draft.condition);
    const probeHost = probeHostForRule(parsed.type, parsed.payload, conn?.host);
    setVerification({
      ruleId,
      draft,
      probeHost,
      closeExisting,
      previousRule,
      status: "running",
      report: null,
    });
    try {
      await applyExternalOverrides(nextOverrides, "connection");
    } catch {
      // The store already surfaced the error toast; nothing was persisted.
      setVerification(null);
      return;
    }
    await runVerification(ruleId, draft, probeHost, closeExisting);
  };

  const runVerification = async (
    ruleId: string,
    draft: RuleDraftInput,
    probeHost: string | undefined,
    closeExisting: boolean
  ) => {
    try {
      const report = await verifyRuleEffect(draft, probeHost, closeExisting);
      setVerification((previous) =>
        previous && previous.ruleId === ruleId
          ? { ...previous, status: "done", report, error: undefined }
          : previous
      );
    } catch (error) {
      setVerification((previous) =>
        previous && previous.ruleId === ruleId
          ? {
              ...previous,
              status: "failed",
              error: error instanceof Error ? error.message : String(error),
            }
          : previous
      );
    }
  };

  const retryVerify = async () => {
    if (!verification) return;
    const { ruleId, draft, probeHost, closeExisting } = verification;
    setVerification((previous) =>
      previous && previous.ruleId === ruleId
        ? { ...previous, status: "running", report: null, error: undefined }
        : previous
    );
    await runVerification(ruleId, draft, probeHost, closeExisting);
  };

  const undoRule = async () => {
    if (!verification) return;
    const { ruleId, previousRule } = verification;
    const nextRules = previousRule
      ? policySaved.rules.map((rule) => (rule.id === ruleId ? previousRule : rule))
      : policySaved.rules.filter((rule) => rule.id !== ruleId);
    setVerification(null);
    try {
      await applyExternalOverrides(
        { version: 2, policies: policySaved.policies, rules: nextRules },
        "connection"
      );
    } catch {
      // applyExternalOverrides surfaces its own error toast.
    }
  };

  return (
    <RightDrawer
      open={!!conn}
      onClose={onClose}
      title={t("connections.detail.title")}
      ariaLabel={t("connections.detail.ariaLabel")}
      closeLabel={t("connections.detail.closeLabel")}
      className="max-w-md"
    >
      {conn && (
        <>
          <div className="space-y-3 text-xs">
            {buildDetailRows(conn, t).map(({ key, label, value, condition }) => (
              <div
                key={key}
                className="flex items-start justify-between gap-4 border-b border-line pb-2.5"
              >
                <span className="shrink-0 text-fg-muted">{label}</span>
                <span className="flex min-w-0 items-center justify-end gap-1.5">
                  <Num className="text-right font-medium break-all text-fg">{value}</Num>
                  {condition && (
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      title={t("connections.detail.makeRule", { field: label })}
                      aria-label={t("connections.detail.makeRule", { field: label })}
                      className="shrink-0 rounded text-fg-muted"
                      onClick={() => openRuleDialog(condition)}
                    >
                      <Icon icon={Plus} size="xs" />
                    </Button>
                  )}
                </span>
              </div>
            ))}
            <div className="space-y-1.5 pt-1">
              <div className="flex flex-wrap items-center gap-2">
                <Button size="sm" variant="secondary" onClick={() => openRuleDialog(null)}>
                  <Icon icon={Plus} />
                  {t("connections.detail.addRule")}
                </Button>
                {(conn.host || conn.destinationIP) && (
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() =>
                      openTargetDiagnostics(conn.host || conn.destinationIP, conn.chains[0] ?? null)
                    }
                  >
                    <Icon icon={Search} />
                    {t("targetDiagnostics.diagnoseTarget")}
                  </Button>
                )}
              </div>
              <p className="text-caption leading-relaxed text-fg-muted">
                {t("connections.detail.addRuleHint")}
              </p>
            </div>
            {verification && (
              <VerificationPanel
                t={t}
                state={verification}
                onRetry={() => void retryVerify()}
                onUndo={() => void undoRule()}
              />
            )}
          </div>
          <AddRuleDialog
            open={ruleDialogOpen}
            topology={topology}
            policies={mergedPolicies}
            initialValues={initialValues}
            existingRuleFor={existingRuleFor}
            preflight={checkRule}
            closeExistingOption
            onClose={closeRuleDialog}
            onAdd={(draft, note, replaceId, closeExisting) => {
              void handleAdd(draft, note, replaceId, closeExisting);
            }}
          />
        </>
      )}
    </RightDrawer>
  );
}

const VERIFY_ICONS: Record<RuleVerifyStatus, LucideIcon> = {
  verified: CheckCircle2,
  loaded: CheckCircle2,
  notLoaded: XCircle,
  mismatched: XCircle,
  notObserved: AlertTriangle,
  unavailable: AlertTriangle,
};

function verificationToneClass(status: RuleVerifyStatus): string {
  if (status === "verified" || status === "loaded") return "text-success";
  if (status === "notObserved" || status === "unavailable") return "text-warning";
  return "text-danger";
}

function verificationHeadline(t: TFunction, report: RuleVerifyReport, matchedRule: string): string {
  const position = report.rulePosition ?? 0;
  switch (report.status) {
    case "verified":
      return t("connections.detail.verify.verified", { position, ms: report.probeMs ?? 0 });
    case "loaded":
      return t("connections.detail.verify.loaded", { position });
    case "notObserved":
      return t("connections.detail.verify.notObserved", { position });
    case "notLoaded":
      return t("connections.detail.verify.notLoaded");
    case "mismatched":
      return t("connections.detail.verify.mismatched", { rule: matchedRule });
    default:
      return t("connections.detail.verify.unavailable");
  }
}

function VerificationPanel({
  t,
  state,
  onRetry,
  onUndo,
}: {
  t: TFunction;
  state: VerificationState;
  onRetry: () => void;
  onUndo: () => void;
}) {
  const running = state.status === "running";
  return (
    <section
      aria-label={t("connections.detail.verify.title")}
      className="space-y-2 rounded-md border border-line bg-subtle/30 p-3"
    >
      <div className="text-caption text-fg-muted">{t("connections.detail.verify.title")}</div>
      <VerificationBody t={t} state={state} />
      <div className="flex flex-wrap gap-2 pt-1">
        <Button size="sm" variant="secondary" disabled={running} onClick={onRetry}>
          <Icon icon={RotateCcw} />
          {t("connections.detail.verify.retry")}
        </Button>
        <Button size="sm" variant="ghost" onClick={onUndo}>
          <Icon icon={Undo2} />
          {t("connections.detail.verify.undo")}
        </Button>
      </div>
    </section>
  );
}

function VerificationBody({ t, state }: { t: TFunction; state: VerificationState }) {
  if (state.status === "running") {
    return (
      <div className="flex items-center gap-2 text-fg-secondary">
        <Icon icon={Loader2} className="animate-spin motion-reduce:animate-none" />
        {t("connections.detail.verify.running")}
      </div>
    );
  }
  if (state.status === "failed") {
    return (
      <InlineAlert variant="error">
        {t("connections.detail.verify.failed", { error: state.error ?? "" })}
      </InlineAlert>
    );
  }
  if (!state.report) {
    return <InlineAlert variant="warning">{t("connections.detail.verify.noReport")}</InlineAlert>;
  }
  return <VerificationSummary t={t} report={state.report} />;
}

function VerificationSummary({ t, report }: { t: TFunction; report: RuleVerifyReport }) {
  const matchedRule = report.matchedType
    ? formatMatchedRule({
        type: report.matchedType,
        payload: report.matchedPayload ?? "",
        target: report.matchedTarget ?? "",
      })
    : "";
  const StatusIcon = VERIFY_ICONS[report.status];
  const toneClass = verificationToneClass(report.status);
  const headline = verificationHeadline(t, report, matchedRule);

  return (
    <div className="space-y-1">
      <div className={`flex items-start gap-2 font-medium ${toneClass}`}>
        <Icon icon={StatusIcon} className="mt-0.5" />
        <span className="break-words">{headline}</span>
      </div>
      {report.chains.length > 0 && (
        <div className="text-caption break-all text-fg-secondary">
          {t("connections.detail.verify.chain", { chain: report.chains.join(" ← ") })}
        </div>
      )}
      {report.closedConnections > 0 && (
        <div className="text-caption text-fg-muted">
          {t("connections.detail.verify.closed", { count: report.closedConnections })}
        </div>
      )}
      {report.status === "notObserved" && (
        <div className="text-caption text-fg-muted">
          {t("connections.detail.verify.notObservedHint")}
        </div>
      )}
    </div>
  );
}
