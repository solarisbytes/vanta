import { useEffect, useMemo, useState, type ReactNode } from "react";
import { ExternalLink, Loader2, RefreshCw, ShieldCheck } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  ConfirmDialog,
  Icon,
  Input,
  Num,
  RightDrawer,
  SegmentedControl,
  Select,
  Switch,
  Textarea,
  TextButton,
} from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { showErrorToast } from "@/lib/toast";
import { cn } from "@/lib/cn";
import {
  flushMihomoFakeipCache,
  getLeakProtectionStatus,
  getProtectionOverview,
  getRuntimeStatus,
  isTauriRuntime,
  openLeakTestPage,
  queryMihomoDns,
  runLeakCheck,
} from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type {
  DnsQueryResponse,
  LeakCheckItem,
  LeakCheckItemId,
  LeakCheckReport,
  LeakCheckStatus,
  LeakProtectionCheck,
  LeakProtectionCheckId,
  LeakProtectionStatus,
  ProtectionOverview,
  TunDnsPolicy,
} from "@/types/vanta";
import { focusSettingsControl, SettingsSection } from "./SettingsSection";
import { SettingsRow, SettingsRowChevron } from "./SettingsRow";

type BadgeVariant = "neutral" | "success" | "warning" | "danger";

const CHECK_IDS: LeakProtectionCheckId[] = ["core", "tun", "dns", "rules", "strictRoute", "bypass"];

// `dns` is intentionally absent: leak protection locks the DNS policy, so
// pointing at a disabled control would be a dead end.
const CHECK_FIX_TARGETS: Partial<Record<LeakProtectionCheckId, string>> = {
  tun: "network-tun",
  strictRoute: "network-core-tuning",
  bypass: "network-core-tuning",
};

const LEAK_FIX_TARGETS: Partial<Record<LeakCheckItemId, string>> = {
  tunMode: "network-tun",
  ipv6Leak: "network-ipv6",
};

const POLICY_OPTIONS: TunDnsPolicy[] = ["leak_safe", "custom", "profile"];

function previewStatus(
  enabled: boolean,
  coreRunning: boolean,
  tunEnabled: boolean
): LeakProtectionStatus {
  if (!enabled) return { enabled: false, state: "off", checks: [] };
  const checks: LeakProtectionCheck[] = CHECK_IDS.map((id) => ({
    id,
    passed: id === "core" ? coreRunning : coreRunning && tunEnabled,
  }));
  return {
    enabled: true,
    state: checks.every((check) => check.passed) ? "active" : "degraded",
    checks,
  };
}

function overallStatus(report: LeakCheckReport): LeakCheckStatus {
  if (report.items.some((item) => item.status === "fail")) return "fail";
  if (report.items.some((item) => item.status === "warn")) return "warn";
  if (report.items.length === 0 || report.items.every((item) => item.status === "info")) {
    return "info";
  }
  return "pass";
}

function statusVariant(status: LeakCheckStatus): BadgeVariant {
  if (status === "pass") return "success";
  if (status === "warn") return "warning";
  if (status === "fail") return "danger";
  return "neutral";
}

function statusDot(status: LeakCheckStatus): string {
  if (status === "pass") return "bg-success";
  if (status === "warn") return "bg-warning";
  if (status === "fail") return "bg-danger";
  return "bg-fg-muted";
}

const SEVERITY_RANK: Record<LeakCheckStatus, number> = { info: 3, pass: 0, warn: 1, fail: 2 };

function toastRank(items: LeakCheckItem[]): number {
  return items.reduce((rank, item) => Math.max(rank, SEVERITY_RANK[item.status]), 0);
}

function resolveLeakFixTarget(
  itemId: LeakCheckItemId,
  leakProtectionEnabled: boolean,
  tunEnabled: boolean
): string | undefined {
  if (itemId === "systemDns" || itemId === "upstreamDns") {
    if (leakProtectionEnabled) return "dns-protection";
    return tunEnabled ? "dns-policy" : "network-tun";
  }
  return LEAK_FIX_TARGETS[itemId];
}

const ENCRYPTED_DNS_PATTERN = /^(https|tls|quic|h3):\/\//i;

function isValidEncryptedDns(entry: string): boolean {
  return ENCRYPTED_DNS_PATTERN.test(entry);
}

function parseNameserverEntries(raw: string): string[] {
  return raw
    .split(/[\n,]/)
    .map((entry) => entry.trim())
    .filter(Boolean);
}

function formatNameserverLines(raw: string): string {
  return parseNameserverEntries(raw).join("\n");
}

interface DnsOverviewDeps {
  configFingerprint: string;
  tunEnabled: boolean;
  tunDnsPolicy: TunDnsPolicy;
  leakProtectionEnabled: boolean;
  coreRunning: boolean;
  busy: boolean;
  strictBusy: boolean;
}

function useDnsProtectionOverview({
  configFingerprint,
  tunEnabled,
  tunDnsPolicy,
  leakProtectionEnabled,
  coreRunning,
  busy,
  strictBusy,
}: DnsOverviewDeps) {
  const { t } = useTranslation();
  const overrides = useAppStore((s) => s.policySaved);
  const applyRuntimeStatus = useAppStore((s) => s.applyRuntimeStatus);

  const [overview, setOverview] = useState<ProtectionOverview | null>(null);
  const [overviewError, setOverviewError] = useState(false);
  const [overviewLoading, setOverviewLoading] = useState(isTauriRuntime());
  const [protectionFailed, setProtectionFailed] = useState(false);
  const [reloadToken, setReloadToken] = useState(0);

  useEffect(() => {
    if (!isTauriRuntime()) {
      setOverviewLoading(false);
      return;
    }
    let active = true;
    setOverviewLoading(true);
    void getProtectionOverview()
      .then((next) => {
        if (!active) return;
        setOverviewError(false);
        setProtectionFailed(false);
        setOverview(next);
      })
      .catch(() => {
        if (!active) return;
        setOverviewError(true);
        setOverview(null);
      })
      .finally(() => {
        if (active) setOverviewLoading(false);
      });
    return () => {
      active = false;
    };
  }, [configFingerprint, overrides, busy, strictBusy, reloadToken]);

  // Keep the protection verdict honest while visible: a crashed core/service
  // must not leave a stale green badge on screen.
  useEffect(() => {
    if (!leakProtectionEnabled) return;
    let cancelled = false;
    const refresh = async () => {
      if (document.hidden) return;
      try {
        const runtime = await getRuntimeStatus();
        if (cancelled) return;
        if (runtime) applyRuntimeStatus(runtime);
        const next = await getLeakProtectionStatus();
        if (cancelled || !next) return;
        setProtectionFailed(false);
        setOverview((prev) => (prev ? { ...prev, protection: next } : prev));
      } catch {
        if (!cancelled) setProtectionFailed(true);
      }
    };
    const timer = window.setInterval(() => void refresh(), 10_000);
    const onVisibilityChange = () => {
      if (!document.hidden) void refresh();
    };
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [leakProtectionEnabled, applyRuntimeStatus]);

  const config = overview?.dns ?? null;
  const protectionStatus = overview?.protection ?? null;

  let effectiveStatus: LeakProtectionStatus | null = null;
  if (!leakProtectionEnabled) {
    effectiveStatus = { enabled: false, state: "off", checks: [] };
  } else if (!protectionFailed) {
    if (protectionStatus?.enabled) {
      effectiveStatus = protectionStatus;
    } else if (!isTauriRuntime()) {
      effectiveStatus = previewStatus(true, coreRunning, tunEnabled);
    }
  }

  const protectionPending = busy || (leakProtectionEnabled && overviewLoading);
  const protectionActive =
    leakProtectionEnabled && effectiveStatus?.state === "active" && !protectionPending;
  const protectionDegraded =
    leakProtectionEnabled && effectiveStatus?.state === "degraded" && !protectionPending;

  let effectivePolicy: TunDnsPolicy = tunDnsPolicy;
  if (leakProtectionEnabled) effectivePolicy = "leak_safe";
  else if (!tunEnabled) effectivePolicy = "profile";
  const policyLocked = leakProtectionEnabled || !tunEnabled;

  let modeLabel = t("settings.dnsProtection.summary.modeDisabled");
  if (config?.mode === "fake-ip") {
    modeLabel = t("settings.dnsProtection.summary.modeFakeIp");
  } else if (config?.mode === "redir-host") {
    modeLabel = t("settings.dnsProtection.summary.modeRedirHost");
  }
  const policyLabel = t(`settings.dnsProtection.policy.${effectivePolicy}`);

  let protectionBadge: ReactNode;
  if (leakProtectionEnabled) {
    if (protectionPending) {
      protectionBadge = (
        <Badge variant="neutral">{t("settings.dnsProtection.protection.badge.checking")}</Badge>
      );
    } else if (protectionActive) {
      protectionBadge = (
        <Badge variant="success">{t("settings.dnsProtection.protection.badge.active")}</Badge>
      );
    } else {
      protectionBadge = (
        <Badge variant="warning">{t("settings.dnsProtection.protection.badge.degraded")}</Badge>
      );
    }
  }

  return {
    config,
    overviewError,
    overviewLoading,
    effectiveStatus,
    protectionDegraded,
    protectionBadge,
    effectivePolicy,
    policyLocked,
    modeLabel,
    policyLabel,
    reload: () => setReloadToken((value) => value + 1),
  };
}

/**
 * Effective DNS status, leak protection controls, DNS policy, custom encrypted
 * upstreams, and the on-demand leak self-check, all inline in Settings.
 */
export function DnsProtectionSection() {
  const { t } = useTranslation();
  const tunEnabled = useAppStore((s) => s.tunEnabled);
  const ipv6 = useAppStore((s) => s.ipv6);
  const activeProfileId = useAppStore((s) => s.activeProfileId);
  const composition = useAppStore((s) => s.composition);
  const tunDnsPolicy = useAppStore((s) => s.tunDnsPolicy);
  const tunDnsNameservers = useAppStore((s) => s.tunDnsNameservers);
  const tunStack = useAppStore((s) => s.tunStack);
  const tunStrictRoute = useAppStore((s) => s.tunStrictRoute);
  const bypassEntries = useAppStore((s) => s.bypassEntries);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const updatedAt = useAppStore((s) =>
    Math.max(
      0,
      ...s.composition.sources.map(
        (source) => s.profiles.find((profile) => profile.id === source.profileId)?.updatedAt ?? 0
      )
    )
  );

  const leakProtectionEnabled = useAppStore((s) => s.leakProtectionEnabled);
  const toggleLeakProtection = useAppStore((s) => s.toggleLeakProtection);
  const leakProtectionStrict = useAppStore((s) => s.leakProtectionStrict);
  const coreRunning = useAppStore((s) => s.coreRunning);
  const serviceRunning = useAppStore((s) => s.serviceRunning);
  const toggleLeakProtectionStrict = useAppStore((s) => s.toggleLeakProtectionStrict);
  const pushToast = useAppStore((s) => s.pushToast);

  const [nameserversInput, setNameserversInput] = useState(() =>
    formatNameserverLines(tunDnsNameservers)
  );
  const [yamlDrawerOpen, setYamlDrawerOpen] = useState(false);
  const [confirmFlushOpen, setConfirmFlushOpen] = useState(false);

  const [report, setReport] = useState<LeakCheckReport | null>(null);
  const [reportFingerprint, setReportFingerprint] = useState<string | null>(null);
  const [dnsQueryName, setDnsQueryName] = useState("");
  const [dnsQueryType, setDnsQueryType] = useState("A");
  const [dnsQueryResult, setDnsQueryResult] = useState<DnsQueryResponse | null>(null);

  const { pending: busy, run: runToggleProtection } = useAsyncAction();
  const { pending: strictBusy, run: runToggleStrict } = useAsyncAction();
  const { pending: checking, run: runLeakCheckAction } = useAsyncAction();
  const { pending: flushing, run: runFlushFakeIp } = useAsyncAction();
  const { pending: queryingDns, run: runDnsQuery } = useAsyncAction();

  const handleToggleProtection = (next: boolean) =>
    runToggleProtection(() => toggleLeakProtection(next));

  const configFingerprint = useMemo(
    () =>
      JSON.stringify({
        tunEnabled,
        leakProtectionEnabled,
        leakProtectionStrict,
        ipv6,
        tunDnsPolicy,
        tunDnsNameservers,
        tunStack,
        tunStrictRoute,
        bypassEntries,
        activeProfileId,
        composition,
        updatedAt: updatedAt ?? 0,
        coreRunning,
        serviceRunning,
      }),
    [
      tunEnabled,
      leakProtectionEnabled,
      leakProtectionStrict,
      ipv6,
      tunDnsPolicy,
      tunDnsNameservers,
      tunStack,
      tunStrictRoute,
      bypassEntries,
      activeProfileId,
      composition,
      updatedAt,
      coreRunning,
      serviceRunning,
    ]
  );

  const {
    config,
    overviewError,
    overviewLoading,
    effectiveStatus,
    protectionDegraded,
    protectionBadge,
    effectivePolicy,
    policyLocked,
    modeLabel,
    policyLabel,
    reload,
  } = useDnsProtectionOverview({
    configFingerprint,
    tunEnabled,
    tunDnsPolicy,
    leakProtectionEnabled,
    coreRunning,
    busy,
    strictBusy,
  });

  useEffect(() => {
    setNameserversInput(formatNameserverLines(tunDnsNameservers));
  }, [tunDnsNameservers]);

  const reportStale = report !== null && reportFingerprint !== configFingerprint;

  const handleToggleStrict = (next: boolean) =>
    runToggleStrict(() => toggleLeakProtectionStrict(next));

  const handleRunLeakCheck = () =>
    runLeakCheckAction(async () => {
      try {
        const next = await runLeakCheck();
        if (!next) {
          showErrorToast(
            pushToast,
            t("settings.dnsProtection.selfCheck.toast.failed"),
            t("settings.dnsProtection.selfCheck.emptyReport")
          );
          return;
        }
        setReport(next);
        setReportFingerprint(configFingerprint);
        const overall = overallStatus(next);
        const rank = toastRank(next.items);
        let variant: "success" | "warning" | "error" = "warning";
        if (rank === 0) variant = "success";
        else if (rank === 2) variant = "error";
        pushToast({
          title: t("settings.dnsProtection.selfCheck.toast.completed"),
          description: t(`settings.dnsProtection.selfCheck.overall.${overall}`),
          variant,
        });
      } catch (err) {
        showErrorToast(pushToast, t("settings.dnsProtection.selfCheck.toast.failed"), err);
      }
    });

  const handleOpenBrowser = async () => {
    try {
      await openLeakTestPage();
    } catch (err) {
      showErrorToast(pushToast, t("settings.dnsProtection.selfCheck.toast.openFailed"), err);
    }
  };

  const handleFlushFakeIp = () =>
    runFlushFakeIp(async () => {
      try {
        await flushMihomoFakeipCache();
        setConfirmFlushOpen(false);
        pushToast({
          title: t("settings.dnsProtection.ops.flushFakeIp.done"),
          variant: "success",
        });
      } catch (err) {
        showErrorToast(pushToast, t("settings.dnsProtection.ops.flushFakeIp.failed"), err);
      }
    });

  const handleDnsQuery = () => {
    const trimmed = dnsQueryName.trim();
    if (!trimmed) return;
    void runDnsQuery(async () => {
      try {
        const result = await queryMihomoDns(trimmed, dnsQueryType);
        setDnsQueryResult(result);
      } catch (err) {
        showErrorToast(pushToast, t("settings.dnsProtection.ops.dnsQuery.failed"), err);
      }
    });
  };

  const parsedNameservers = parseNameserverEntries(nameserversInput);
  const invalidNameservers = parsedNameservers.filter((entry) => !isValidEncryptedDns(entry));
  const nameserversTooMany = parsedNameservers.length > 8;
  const nameserversDirty =
    parsedNameservers.join(",") !== parseNameserverEntries(tunDnsNameservers).join(",");
  const canSaveNameservers =
    nameserversDirty &&
    parsedNameservers.length > 0 &&
    invalidNameservers.length === 0 &&
    !nameserversTooMany;

  let policyHint: { text: string; tone: "muted" | "warning" } | null = null;
  if (leakProtectionEnabled) {
    policyHint = { text: t("settings.dnsProtection.policy.lockedHint"), tone: "muted" };
  } else if (!tunEnabled) {
    policyHint = { text: t("settings.dnsProtection.policy.tunOffHint"), tone: "muted" };
  } else if (tunDnsPolicy !== "leak_safe") {
    policyHint = { text: t("settings.dnsProtection.policy.warning"), tone: "warning" };
  }

  const reportOverall = report ? overallStatus(report) : null;

  let selfCheckBadge: ReactNode;
  if (report) {
    if (reportStale) {
      selfCheckBadge = (
        <Badge variant="warning">{t("settings.dnsProtection.selfCheck.staleBadge")}</Badge>
      );
    } else {
      selfCheckBadge = (
        <Badge variant={statusVariant(reportOverall ?? "info")}>
          {t(`settings.dnsProtection.selfCheck.overall.${reportOverall ?? "info"}`)}
        </Badge>
      );
    }
  }

  const upstreamSummary = config
    ? `${t("settings.dnsProtection.summary.upstream")}: ${config.nameservers.join(" · ") || "—"}`
    : "";
  const canOpenYaml = Boolean(config?.dnsYaml);

  let summaryRow: ReactNode;
  if (!isTauriRuntime()) {
    summaryRow = <SettingsRow title="—" />;
  } else if (overviewLoading && !config) {
    summaryRow = <SettingsRow title={t("settings.dnsProtection.summary.loading")} />;
  } else if (overviewError || !config) {
    summaryRow = (
      <SettingsRow title={t("settings.dnsProtection.summary.loadError")}>
        <Button variant="secondary" onClick={reload}>
          <Icon icon={RefreshCw} />
          {t("settings.dnsProtection.summary.retry")}
        </Button>
      </SettingsRow>
    );
  } else {
    summaryRow = (
      <SettingsRow
        title={`${modeLabel} · ${policyLabel}`}
        description={
          <Num className="block truncate" title={upstreamSummary}>
            {upstreamSummary}
          </Num>
        }
        onClick={canOpenYaml ? () => setYamlDrawerOpen(true) : undefined}
      >
        {canOpenYaml ? <SettingsRowChevron /> : null}
      </SettingsRow>
    );
  }

  return (
    <>
      <SettingsSection label={t("settings.dnsProtection.section")} id="settings-dns-protection">
        {summaryRow}

        <SettingsRow
          id="dns-protection"
          title={t("settings.dnsProtection.protection.title")}
          titleAccessory={protectionBadge}
          description={
            leakProtectionEnabled
              ? t("settings.dnsProtection.protection.browserNote")
              : t("settings.dnsProtection.protection.offHint")
          }
        >
          <div className="flex shrink-0 items-center gap-2">
            {busy ? <Icon icon={Loader2} className="animate-spin text-fg-muted" /> : null}
            <Switch
              checked={leakProtectionEnabled}
              disabled={busy}
              onCheckedChange={(value) => void handleToggleProtection(value)}
              label={t("settings.dnsProtection.protection.title")}
            />
          </div>
        </SettingsRow>

        {leakProtectionEnabled ? (
          <>
            <div className="border-t border-line px-3 py-2.5">
              {effectiveStatus ? (
                <div className="flex flex-wrap gap-x-5 gap-y-1.5">
                  {effectiveStatus.checks.map((item) => {
                    const fixTarget = CHECK_FIX_TARGETS[item.id];
                    return (
                      <div key={item.id} className="flex items-center gap-1.5 text-caption">
                        <span
                          className={cn(
                            "h-1.5 w-1.5 shrink-0 rounded-full",
                            item.passed ? "bg-success" : "bg-warning"
                          )}
                        />
                        <span className="text-fg-secondary">
                          {t(`settings.dnsProtection.protection.checks.${item.id}`)}
                        </span>
                        <span className="text-fg-muted">
                          {item.passed
                            ? t("settings.dnsProtection.protection.checkState.ok")
                            : t("settings.dnsProtection.protection.checkState.missing")}
                        </span>
                        {!item.passed && fixTarget ? (
                          <TextButton tone="accent" onClick={() => focusSettingsControl(fixTarget)}>
                            {t("settings.dnsProtection.selfCheck.goFix")}
                          </TextButton>
                        ) : null}
                      </div>
                    );
                  })}
                </div>
              ) : (
                <p className="text-caption leading-4 text-fg-muted">
                  {overviewLoading
                    ? t("settings.dnsProtection.protection.statusLoading")
                    : t("settings.dnsProtection.protection.statusUnknown")}
                </p>
              )}
              {protectionDegraded ? (
                <p className="mt-1.5 text-caption leading-4 text-warning">
                  {t("settings.dnsProtection.protection.degradedHint")}
                </p>
              ) : null}
            </div>

            <SettingsRow
              title={t("settings.dnsProtection.protection.strictTitle")}
              description={t("settings.dnsProtection.protection.strictHint")}
            >
              <Switch
                checked={leakProtectionStrict}
                disabled={busy || strictBusy}
                onCheckedChange={(value) => void handleToggleStrict(value)}
                label={t("settings.dnsProtection.protection.strictTitle")}
              />
            </SettingsRow>
          </>
        ) : null}

        <SettingsRow
          id="dns-policy"
          title={t("settings.dnsProtection.policy.title")}
          description={policyHint?.text}
          descriptionTone={policyHint?.tone}
        >
          <SegmentedControl<TunDnsPolicy>
            value={effectivePolicy}
            options={POLICY_OPTIONS.map((policy) => ({
              id: policy,
              label: t(`settings.dnsProtection.policy.${policy}`),
            }))}
            onChange={(next) => void updateSettings({ tunDnsPolicy: next })}
            disabled={policyLocked}
            ariaLabel={t("settings.dnsProtection.policy.title")}
          />
        </SettingsRow>

        {effectivePolicy === "custom" && !policyLocked ? (
          <div className="border-t border-line px-3 py-2.5">
            <div className="flex items-center justify-between gap-2">
              <p className="text-xs font-medium text-fg">
                {t("settings.dnsProtection.customNameservers.title")}
              </p>
              <Num className="text-caption text-fg-muted">
                {t("settings.dnsProtection.customNameservers.count", {
                  count: parsedNameservers.length,
                })}
              </Num>
            </div>
            <p className="mt-0.5 text-caption leading-4 text-fg-muted">
              {t("settings.dnsProtection.customNameservers.hint")}
            </p>
            <Textarea
              mono
              className="mt-2 min-h-16 bg-subtle text-caption"
              value={nameserversInput}
              placeholder={t("settings.dnsProtection.customNameservers.placeholder")}
              aria-label={t("settings.dnsProtection.customNameservers.title")}
              onChange={(event) => setNameserversInput(event.target.value)}
            />
            {invalidNameservers.length > 0 ? (
              <p className="mt-1.5 text-caption leading-4 text-danger">
                {t("settings.dnsProtection.customNameservers.invalid", {
                  entries: invalidNameservers.join(", "),
                })}
              </p>
            ) : null}
            {nameserversTooMany ? (
              <p className="mt-1.5 text-caption leading-4 text-danger">
                {t("settings.dnsProtection.customNameservers.tooMany")}
              </p>
            ) : null}
            {config?.customFallback ? (
              <p className="mt-1.5 text-caption leading-4 text-warning">
                {t("settings.dnsProtection.customNameservers.fallback")}
              </p>
            ) : null}
            {config && !nameserversDirty && config.customRejected.length > 0 ? (
              <p className="mt-1.5 text-caption leading-4 text-warning">
                {t("settings.dnsProtection.customNameservers.rejected", {
                  entries: config.customRejected.join(", "),
                })}
              </p>
            ) : null}
            <div className="mt-2">
              <Button
                variant="primary"
                disabled={!canSaveNameservers}
                onClick={() =>
                  void updateSettings({ tunDnsNameservers: parsedNameservers.join(", ") })
                }
              >
                {t("settings.dnsProtection.customNameservers.save")}
              </Button>
            </div>
          </div>
        ) : null}

        <SettingsRow title={t("settings.dnsProtection.ops.flushFakeIp.title")}>
          <Button
            variant="danger"
            aria-label={t("settings.dnsProtection.ops.flushFakeIp.title")}
            disabled={!coreRunning || flushing}
            onClick={() => setConfirmFlushOpen(true)}
          >
            {flushing ? <Icon icon={Loader2} className="animate-spin" /> : null}
            {t("settings.common.clear")}
          </Button>
        </SettingsRow>

        <div className="space-y-2 border-t border-line px-3 py-2.5">
          <div className="flex flex-wrap items-center gap-2">
            <span className="mr-auto text-xs font-medium text-fg">
              {t("settings.dnsProtection.ops.dnsQuery.title")}
            </span>
            <Input
              value={dnsQueryName}
              mono
              disabled={!coreRunning || queryingDns}
              containerClassName="w-44"
              aria-label={t("settings.dnsProtection.ops.dnsQuery.domainAria")}
              placeholder={t("settings.dnsProtection.ops.dnsQuery.placeholder")}
              onChange={(event) => setDnsQueryName(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") handleDnsQuery();
              }}
            />
            <Select
              value={dnsQueryType}
              disabled={!coreRunning || queryingDns}
              className="w-auto shrink-0"
              aria-label={t("settings.dnsProtection.ops.dnsQuery.typeAria")}
              onChange={(event) => setDnsQueryType(event.target.value)}
            >
              {["A", "AAAA", "CNAME", "TXT"].map((kind) => (
                <option key={kind} value={kind}>
                  {kind}
                </option>
              ))}
            </Select>
            <Button
              variant="secondary"
              disabled={!coreRunning || queryingDns || !dnsQueryName.trim()}
              onClick={handleDnsQuery}
            >
              {queryingDns ? <Icon icon={Loader2} className="animate-spin" /> : null}
              {t("settings.dnsProtection.ops.dnsQuery.button")}
            </Button>
          </div>
          {dnsQueryResult && (
            <div className="space-y-1.5 rounded-md border border-line bg-subtle/40 p-2 text-caption">
              <div className="flex items-center gap-2">
                <Num className="font-medium text-fg">
                  {dnsQueryResult.name} ({dnsQueryResult.recordType})
                </Num>
                <Badge variant={dnsQueryResult.isFakeIp ? "warning" : "success"}>
                  {dnsQueryResult.isFakeIp
                    ? t("settings.dnsProtection.ops.dnsQuery.fakeIpBadge")
                    : t("settings.dnsProtection.ops.dnsQuery.realIpBadge")}
                </Badge>
              </div>
              {dnsQueryResult.answers.length === 0 ? (
                <p className="text-fg-muted">{t("settings.dnsProtection.ops.dnsQuery.empty")}</p>
              ) : (
                <Num as="ul" className="space-y-0.5 text-fg-secondary">
                  {dnsQueryResult.answers.map((ans, index) => (
                    <li key={`${ans.name}-${ans.data}-${index}`}>
                      {ans.data} · TTL {ans.ttl}s
                    </li>
                  ))}
                </Num>
              )}
            </div>
          )}
        </div>

        <SettingsRow
          title={t("settings.dnsProtection.selfCheck.title")}
          titleAccessory={selfCheckBadge}
          description={t("settings.dnsProtection.selfCheck.disclaimer")}
        >
          <div className="flex shrink-0 items-center gap-1.5">
            <Button variant="ghost" onClick={() => void handleOpenBrowser()}>
              <Icon icon={ExternalLink} />
              {t("settings.dnsProtection.selfCheck.openBrowserShort")}
            </Button>
            <Button
              variant="secondary"
              disabled={checking}
              onClick={() => void handleRunLeakCheck()}
            >
              {checking ? (
                <Icon icon={Loader2} className="animate-spin" />
              ) : (
                <Icon icon={ShieldCheck} />
              )}
              {checking
                ? t("settings.dnsProtection.selfCheck.running")
                : t("settings.dnsProtection.selfCheck.run")}
            </Button>
          </div>
        </SettingsRow>

        {report ? (
          <div className="border-t border-line">
            {reportStale ? (
              <div className="border-b border-line px-3 py-2 text-caption leading-4 text-warning">
                {t("settings.dnsProtection.selfCheck.staleHint")}
              </div>
            ) : null}
            {report.items.map((item) => {
              const fixTarget = resolveLeakFixTarget(item.id, leakProtectionEnabled, tunEnabled);
              return (
                <div
                  key={item.id}
                  className="relative px-3 py-2.5 before:absolute before:inset-x-0 before:top-0 before:h-px before:bg-line first:before:hidden"
                >
                  <div className="flex items-center justify-between gap-3">
                    <div className="flex min-w-0 items-center gap-2">
                      <span
                        className={cn("h-1.5 w-1.5 shrink-0 rounded-full", statusDot(item.status))}
                      />
                      <span className="truncate text-xs font-medium text-fg">
                        {t(`settings.dnsProtection.selfCheck.items.${item.id}.title`, {
                          defaultValue: item.id,
                        })}
                      </span>
                    </div>
                    <div className="flex shrink-0 items-center gap-2">
                      {fixTarget && (item.status === "fail" || item.status === "warn") ? (
                        <TextButton
                          tone="accent"
                          className="text-caption"
                          onClick={() => focusSettingsControl(fixTarget)}
                        >
                          {t("settings.dnsProtection.selfCheck.goFix")}
                        </TextButton>
                      ) : null}
                      <Badge variant={statusVariant(item.status)}>
                        {t(`settings.dnsProtection.selfCheck.status.${item.status}`)}
                      </Badge>
                    </div>
                  </div>
                  <p className="mt-1 pl-3.5 text-caption leading-4 text-fg-muted">
                    {t(`settings.dnsProtection.selfCheck.items.${item.id}.desc.${item.status}`, {
                      defaultValue: t(`settings.dnsProtection.selfCheck.generic.${item.status}`),
                    })}
                  </p>
                  {item.detail ? (
                    <Num
                      as="p"
                      className="mt-1 pl-3.5 text-caption leading-4 break-all text-fg-secondary"
                    >
                      {item.detail}
                    </Num>
                  ) : null}
                </div>
              );
            })}
          </div>
        ) : null}
      </SettingsSection>
      <RightDrawer
        open={yamlDrawerOpen}
        onClose={() => setYamlDrawerOpen(false)}
        title={t("settings.dnsProtection.advanced.showYaml")}
        closeLabel={t("settings.common.close")}
        className="max-w-xl"
      >
        <Num
          as="pre"
          className="text-caption leading-relaxed whitespace-pre-wrap text-fg-secondary"
        >
          {config?.dnsYaml ?? ""}
        </Num>
      </RightDrawer>

      <ConfirmDialog
        open={confirmFlushOpen}
        title={t("settings.dnsProtection.ops.flushFakeIp.confirmTitle")}
        description={t("settings.dnsProtection.ops.flushFakeIp.confirmDescription")}
        confirmText={t("settings.dnsProtection.ops.flushFakeIp.confirm")}
        cancelText={t("settings.common.cancel")}
        loading={flushing}
        onCancel={() => {
          if (!flushing) setConfirmFlushOpen(false);
        }}
        onConfirm={handleFlushFakeIp}
      />
    </>
  );
}
