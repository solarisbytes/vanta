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
import { runEgressDiagnostics, runNetworkDiagnostics } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { DiagnosticEgressIpStage, NetworkDiagnosticsReport } from "@/types/vanta";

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

  const [input, setInput] = useState("");
  const [running, setRunning] = useState(false);
  const [report, setReport] = useState<NetworkDiagnosticsReport | null>(null);
  const [egress, setEgress] = useState<DiagnosticEgressIpStage | null>(null);
  const [egressLoading, setEgressLoading] = useState(false);
  const lastAutoKeyRef = useRef<string | null>(null);
  const runSeqRef = useRef(0);
  const egressSeqRef = useRef(0);

  const runDiagnosis = useCallback(
    async (rawTarget: string, preferredProbeNode: string | null) => {
      const trimmed = rawTarget.trim();
      if (!trimmed) return;
      const seq = ++runSeqRef.current;
      egressSeqRef.current += 1;
      setRunning(true);
      setReport(null);
      setEgress(null);
      setEgressLoading(false);
      try {
        const result = await runNetworkDiagnostics({
          target: trimmed,
          probeNode: preferredProbeNode,
        });
        if (seq !== runSeqRef.current) return;
        setReport(result);
      } catch (err) {
        if (seq !== runSeqRef.current) return;
        showErrorToast(pushToast, t("targetDiagnostics.runFailed"), err);
      } finally {
        if (seq === runSeqRef.current) setRunning(false);
      }
    },
    [pushToast, t]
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
      return;
    }
    setInput(state.target);
    const trimmed = state.target.trim();
    const key = `${trimmed}\u0000${state.probeNode ?? ""}`;
    if (trimmed && lastAutoKeyRef.current !== key) {
      lastAutoKeyRef.current = key;
      void runDiagnosis(trimmed, state.probeNode);
    }
  }, [state.open, state.target, state.probeNode, runDiagnosis]);

  const dns = report?.dns;
  const rule = report?.ruleMatch;
  const connectivity = report?.connectivity;
  const routeChain = report?.routeChain ?? [];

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
          }}
        >
          <Input
            size="sm"
            mono
            value={input}
            placeholder={t("targetDiagnostics.placeholder")}
            aria-label={t("targetDiagnostics.inputAria")}
            onChange={(e) => setInput(e.target.value)}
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
