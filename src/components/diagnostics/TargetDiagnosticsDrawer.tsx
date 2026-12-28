import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowRight, Globe, Loader2, Search } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  DrawerSection,
  DrawerSections,
  Icon,
  InlineAlert,
  Input,
  LatencyValue,
  Num,
  RightDrawer,
} from "@/components/ui";
import { showErrorToast } from "@/lib/toast";
import { canonicalEqual } from "@/lib/policyDraft";
import { resolveEffectiveRoute } from "@/lib/proxyGroupGraph";
import { targetVariant } from "@/lib/ruleRuntime";
import { runEgressDiagnostics, runNetworkDiagnostics, testRuleMatch } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type {
  DiagnosticEgressIpStage,
  NetworkDiagnosticsReport,
  ProxyGroup,
  ProxyMode,
  RuleTestResult,
} from "@/types/vanta";

const NON_PROBEABLE_DIAGNOSTIC_TARGETS = new Set(["", "GLOBAL", "REJECT", "REJECT-DROP"]);

function probeableDiagnosticLeaf(node: string | null | undefined): string | null {
  const trimmed = node?.trim() ?? "";
  if (!trimmed || NON_PROBEABLE_DIAGNOSTIC_TARGETS.has(trimmed.toUpperCase())) return null;
  return trimmed;
}

/**
 * Resolve the effective diagnostic route in the frontend. The backend no longer
 * expands policy groups: it only echoes/probes the explicit leaf it is given.
 * Global mode starts at the live GLOBAL selector; rule mode starts at the
 * matched rule target; the caller's hint is only a fallback.
 */
export function resolveDiagnosticRoute(
  mode: ProxyMode,
  ruleTarget: string | null | undefined,
  preferredProbeNode: string | null,
  groups: readonly ProxyGroup[],
  globalGroup: ProxyGroup | null
): { path: string[]; leaf: string | null } {
  if (mode === "direct") return { path: ["DIRECT"], leaf: "DIRECT" };

  const preferred = preferredProbeNode?.trim() || null;
  let initial: string | null;
  if (mode === "global") {
    initial = globalGroup ? "GLOBAL" : preferred;
  } else {
    const target = ruleTarget?.trim();
    initial = target || preferred;
  }
  if (!initial) return { path: [], leaf: null };

  const byName = new Map<string, ProxyGroup>();
  for (const group of groups) byName.set(group.name, group);
  // GLOBAL is excluded from the controller's `groups` list (it is not a rule
  // target), so add the live snapshot as a virtual group for route resolution.
  if (globalGroup) byName.set("GLOBAL", { ...globalGroup, name: "GLOBAL" });

  const route = resolveEffectiveRoute(initial, byName);
  if (!route) return { path: [initial], leaf: probeableDiagnosticLeaf(initial) };
  return { path: route.path, leaf: probeableDiagnosticLeaf(route.leaf) };
}

function formatAsnLabel(egress: DiagnosticEgressIpStage, missingLabel: string): string {
  if (egress.asn === null) {
    return egress.asnDbAvailable ? "—" : missingLabel;
  }
  if (egress.asnOrg) {
    return `AS${egress.asn} · ${egress.asnOrg}`;
  }
  return `AS${egress.asn}`;
}

export function TargetDiagnosticsDrawer() {
  const { t } = useTranslation();
  const state = useAppStore((s) => s.targetDiagnostics);
  const close = useAppStore((s) => s.closeTargetDiagnostics);
  const coreRunning = useAppStore((s) => s.coreRunning);
  const pushToast = useAppStore((s) => s.pushToast);
  const policyDraft = useAppStore((s) => s.policyDraft);
  const policySaved = useAppStore((s) => s.policySaved);
  const draftDirty = !canonicalEqual(policyDraft, policySaved);

  const [input, setInput] = useState("");
  const [running, setRunning] = useState(false);
  const [report, setReport] = useState<NetworkDiagnosticsReport | null>(null);
  const [draftMatch, setDraftMatch] = useState<RuleTestResult | null>(null);
  const [draftMatchError, setDraftMatchError] = useState<string | null>(null);
  const [draftTesting, setDraftTesting] = useState(false);
  const [egress, setEgress] = useState<DiagnosticEgressIpStage | null>(null);
  const [egressLoading, setEgressLoading] = useState(false);
  const lastAutoKeyRef = useRef<string | null>(null);
  const runSeqRef = useRef(0);
  const draftSeqRef = useRef(0);
  const egressSeqRef = useRef(0);
  const runTargetRef = useRef<string | null>(null);

  const resetResults = useCallback(() => {
    runSeqRef.current += 1;
    draftSeqRef.current += 1;
    egressSeqRef.current += 1;
    runTargetRef.current = null;
    setRunning(false);
    setDraftTesting(false);
    setEgressLoading(false);
    setReport(null);
    setDraftMatch(null);
    setDraftMatchError(null);
    setEgress(null);
  }, []);

  const runDiagnosis = useCallback(
    async (rawTarget: string, preferredProbeNode: string | null) => {
      const trimmed = rawTarget.trim();
      if (!trimmed) return;
      const seq = ++runSeqRef.current;
      egressSeqRef.current += 1;
      runTargetRef.current = trimmed;
      setRunning(true);
      setReport(null);
      setEgress(null);
      setEgressLoading(false);
      try {
        // First pass resolves DNS + the matched rule without probing anything:
        // the backend no longer expands policy groups, so the leaf is only
        // known after the frontend resolves the route below.
        const first = await runNetworkDiagnostics({ target: trimmed });
        if (seq !== runSeqRef.current) return;
        if (!first) {
          setReport(null);
          return;
        }

        const { groups, globalGroup } = useAppStore.getState();
        const route = resolveDiagnosticRoute(
          first.mode,
          first.ruleMatch?.matched?.target ?? null,
          preferredProbeNode,
          groups,
          globalGroup
        );

        let nextReport: NetworkDiagnosticsReport = {
          ...first,
          // The backend only echoes/probes the explicit leaf now. Expand the
          // policy chain from the live group graph instead of trusting it.
          routeChain: route.path.length > 0 ? route.path : first.routeChain,
        };

        if (route.leaf) {
          // Probe the resolved leaf; DNS and rule matching are already done.
          const probe = await runNetworkDiagnostics({
            target: trimmed,
            probeNode: route.leaf,
            skipDns: true,
            skipRules: true,
          });
          if (seq !== runSeqRef.current) return;
          nextReport = { ...nextReport, connectivity: probe?.connectivity ?? null };
        } else {
          // The resolved route has no probeable leaf (e.g. REJECT).
          nextReport = { ...nextReport, connectivity: null };
        }
        setReport(nextReport);
      } catch (err) {
        if (seq !== runSeqRef.current) return;
        showErrorToast(pushToast, t("targetDiagnostics.runFailed"), err);
      } finally {
        if (seq === runSeqRef.current) setRunning(false);
      }
    },
    [pushToast, t]
  );

  const runDraftRuleTest = useCallback(
    async (rawTarget: string) => {
      const trimmed = rawTarget.trim();
      if (!trimmed) {
        setDraftMatch(null);
        setDraftMatchError(null);
        return;
      }
      const seq = ++draftSeqRef.current;
      setDraftTesting(true);
      setDraftMatch(null);
      setDraftMatchError(null);
      try {
        const result = await testRuleMatch(trimmed, useAppStore.getState().policyDraft.rules);
        if (seq !== draftSeqRef.current) return;
        if (!result) throw new Error(t("rules.test.unavailable"));
        setDraftMatch(result);
      } catch (err) {
        if (seq !== draftSeqRef.current) return;
        setDraftMatchError(
          err instanceof Error ? err.message : t("rules.test.error", { error: String(err) })
        );
      } finally {
        if (seq === draftSeqRef.current) setDraftTesting(false);
      }
    },
    [t]
  );

  const runEgressLookup = async () => {
    const seq = ++egressSeqRef.current;
    setEgress(null);
    setEgressLoading(true);
    try {
      const res = await runEgressDiagnostics();
      if (seq !== egressSeqRef.current) return;
      setEgress(res);
    } catch (err) {
      if (seq !== egressSeqRef.current) return;
      showErrorToast(pushToast, t("targetDiagnostics.egress.failed"), err);
    } finally {
      if (seq === egressSeqRef.current) setEgressLoading(false);
    }
  };

  useEffect(() => {
    if (!state.open) {
      lastAutoKeyRef.current = null;
      resetResults();
      setInput("");
      return;
    }
    setInput(state.target);
    const trimmed = state.target.trim();
    if (!trimmed) {
      if (runTargetRef.current !== null) resetResults();
      return;
    }
    const key = `${trimmed}\u0000${state.probeNode ?? ""}`;
    if (lastAutoKeyRef.current !== key) {
      lastAutoKeyRef.current = key;
      void runDiagnosis(trimmed, state.probeNode);
      void runDraftRuleTest(trimmed);
    }
  }, [state.open, state.target, state.probeNode, runDiagnosis, runDraftRuleTest, resetResults]);

  const dns = report?.dns;
  const rule = report?.ruleMatch;
  const connectivity = report?.connectivity;
  const routeChain = report?.routeChain ?? [];
  const hasTarget = input.trim().length > 0;

  function renderDnsContent() {
    if (!dns) {
      return <p className="text-xs text-fg-muted">—</p>;
    }
    if (dns.skipped) {
      return <p className="text-xs text-fg-muted">{t("targetDiagnostics.dns.skippedIp")}</p>;
    }
    if (dns.error) {
      return <InlineAlert variant="warning">{dns.error}</InlineAlert>;
    }
    return (
      <div className="space-y-2 text-xs">
        <div className="flex flex-wrap items-center gap-2">
          <Badge variant={dns.isFakeIp ? "warning" : "success"}>
            {dns.isFakeIp ? t("targetDiagnostics.dns.fakeIp") : t("targetDiagnostics.dns.realIp")}
          </Badge>
          {dns.elapsedMs !== null && (
            <Num className="text-caption text-fg-muted">{dns.elapsedMs} ms</Num>
          )}
        </div>
        {dns.answers.length === 0 ? (
          <p className="text-fg-muted">{t("targetDiagnostics.dns.noAnswers")}</p>
        ) : (
          <div className="space-y-1 rounded-md border border-line bg-subtle/30 p-2.5">
            {dns.answers.map((ans, idx) => (
              <div key={`${ans.data}-${idx}`} className="flex items-center justify-between gap-2">
                <Num className="break-all text-fg">{ans.data}</Num>
                <Num className="shrink-0 text-caption text-fg-muted">TTL {ans.ttl}s</Num>
              </div>
            ))}
          </div>
        )}
      </div>
    );
  }

  function renderDraftSection() {
    return (
      <DrawerSection
        title={t("targetDiagnostics.draft.title")}
        description={t("rules.test.subtitle")}
      >
        {draftTesting ? (
          <p className="text-xs text-fg-muted">{t("rules.runtime.summary.loading")}</p>
        ) : draftMatchError ? (
          <p role="alert" className="text-xs break-words text-danger">
            {draftMatchError}
          </p>
        ) : draftMatch?.matched ? (
          <div className="space-y-1 rounded-md border border-line bg-subtle/30 p-2.5">
            <div className="flex flex-wrap items-center gap-2 text-caption text-fg-muted">
              <Num>#{draftMatch.matched.position}</Num>
              <Badge variant="neutral">
                {t(`rules.runtime.sources.${draftMatch.matched.source}`)}
              </Badge>
              <span>
                {t("rules.test.targetLabel")}：
                <Badge variant={targetVariant(draftMatch.matched.target)} mono>
                  {draftMatch.matched.target}
                </Badge>
              </span>
            </div>
            <Num as="code" className="block break-all text-caption text-fg-secondary">
              {draftMatch.matched.line}
            </Num>
            {draftMatch.approximate && (
              <p className="text-caption text-warning">
                {t("rules.test.approximate", { count: draftMatch.skippedUnsupported })}
              </p>
            )}
          </div>
        ) : (
          <p className="text-xs text-fg-muted">{draftMatch ? t("rules.test.noMatch") : "—"}</p>
        )}
      </DrawerSection>
    );
  }

  return (
    <RightDrawer
      open={state.open}
      onClose={close}
      title={t("targetDiagnostics.title")}
      closeLabel={t("targetDiagnostics.closeLabel")}
      className="max-w-md"
    >
      <DrawerSections>
        <form
          className="flex items-center gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            void runDiagnosis(input, null);
            void runDraftRuleTest(input);
          }}
        >
          <Input
            size="sm"
            mono
            value={input}
            placeholder={t("targetDiagnostics.placeholder")}
            aria-label={t("targetDiagnostics.inputAria")}
            onChange={(e) => {
              const value = e.target.value;
              setInput(value);
              // Results describe the last run target; editing it invalidates
              // both the shown report and any in-flight request for the old one.
              if (value.trim() !== (runTargetRef.current ?? "")) resetResults();
            }}
          />
          <Button
            type="submit"
            size="sm"
            variant="primary"
            disabled={running || !input.trim()}
            className="shrink-0"
          >
            <Icon
              icon={running ? Loader2 : Search}
              className={running ? "animate-spin" : undefined}
            />
            {running ? t("targetDiagnostics.running") : t("targetDiagnostics.run")}
          </Button>
        </form>

        {report && (
          <>
            <DrawerSection title={t("targetDiagnostics.dns.title")}>
              {renderDnsContent()}
            </DrawerSection>

            <DrawerSection title={t("targetDiagnostics.rule.title")}>
              {!rule ? (
                <p className="text-xs text-fg-muted">—</p>
              ) : (
                <div className="space-y-2 text-xs">
                  {rule.matched ? (
                    <div className="space-y-1 rounded-md border border-line bg-subtle/30 p-2.5">
                      <Num className="block break-all font-medium text-fg">{rule.matched.line}</Num>
                      <div className="flex flex-wrap items-center gap-2 text-caption text-fg-muted">
                        <Num>#{rule.matched.position}</Num>
                        <Badge variant="neutral">{rule.matched.source}</Badge>
                        <span>
                          {t("targetDiagnostics.rule.target", { target: rule.matched.target })}
                        </span>
                      </div>
                    </div>
                  ) : (
                    <p className="text-fg-muted">{t("targetDiagnostics.rule.noMatch")}</p>
                  )}
                  {(rule.approximate || rule.skippedUnsupported > 0) && (
                    <InlineAlert variant="warning">
                      {t("targetDiagnostics.rule.approximateWarning", {
                        count: rule.skippedUnsupported,
                      })}
                    </InlineAlert>
                  )}
                </div>
              )}
            </DrawerSection>

            {draftDirty && hasTarget && renderDraftSection()}

            <DrawerSection title={t("targetDiagnostics.route.title")}>
              {routeChain.length === 0 ? (
                <p className="text-xs text-fg-muted">{t("targetDiagnostics.route.none")}</p>
              ) : (
                <div className="flex flex-wrap items-center gap-1.5 text-xs">
                  {routeChain.map((step, idx) => (
                    <span key={`${step}-${idx}`} className="inline-flex items-center gap-1.5">
                      {idx > 0 && <Icon icon={ArrowRight} size="xs" className="text-fg-muted" />}
                      <Badge variant={idx === routeChain.length - 1 ? "accent" : "neutral"}>
                        {step}
                      </Badge>
                    </span>
                  ))}
                </div>
              )}
            </DrawerSection>

            <DrawerSection title={t("targetDiagnostics.probe.title")}>
              {!connectivity ? (
                <p className="text-xs text-fg-muted">{t("targetDiagnostics.probe.skipped")}</p>
              ) : (
                <div className="space-y-1.5 rounded-md border border-line bg-subtle/30 p-2.5 text-xs">
                  <div className="flex items-center justify-between gap-2">
                    <span className="truncate font-medium text-fg">{connectivity.nodeName}</span>
                    {connectivity.reachable && connectivity.delayMs !== null ? (
                      <LatencyValue
                        delay={connectivity.delayMs}
                        timeoutLabel={t("targetDiagnostics.probe.timeout")}
                      />
                    ) : (
                      <Badge variant="danger">{t("targetDiagnostics.probe.unreachable")}</Badge>
                    )}
                  </div>
                  <Num className="block break-all text-caption text-fg-muted">
                    {connectivity.targetUrl}
                  </Num>
                  {connectivity.error && (
                    <p className="text-caption text-danger">{connectivity.error}</p>
                  )}
                </div>
              )}
            </DrawerSection>
          </>
        )}

        {!report && hasTarget && renderDraftSection()}

        <DrawerSection
          title={t("targetDiagnostics.egress.title")}
          description={t("targetDiagnostics.egress.privacyNote")}
        >
          <div className="space-y-2">
            <Button
              size="sm"
              variant="secondary"
              disabled={egressLoading || !coreRunning}
              onClick={() => void runEgressLookup()}
            >
              <Icon
                icon={egressLoading ? Loader2 : Globe}
                className={egressLoading ? "animate-spin" : undefined}
              />
              {egressLoading
                ? t("targetDiagnostics.egress.querying")
                : t("targetDiagnostics.egress.button")}
            </Button>
            {egress &&
              (egress.error ? (
                <InlineAlert variant="warning">{egress.error}</InlineAlert>
              ) : (
                <div className="space-y-1 rounded-md border border-line bg-subtle/30 p-2.5 text-xs">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-fg-muted">{t("targetDiagnostics.egress.ipLabel")}</span>
                    <Num className="font-medium text-fg">{egress.ip ?? "—"}</Num>
                  </div>
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-fg-muted">{t("targetDiagnostics.egress.asnLabel")}</span>
                    <Num className="text-fg">
                      {formatAsnLabel(egress, t("targetDiagnostics.egress.asnMissing"))}
                    </Num>
                  </div>
                </div>
              ))}
          </div>
        </DrawerSection>
      </DrawerSections>
    </RightDrawer>
  );
}
