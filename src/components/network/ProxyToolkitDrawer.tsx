import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import QRCode from "qrcode";
import { Check, Copy, Loader2, RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  DetailSwitchRow,
  DrawerSection,
  DrawerSections,
  FormField,
  Icon,
  InlineAlert,
  Num,
  RightDrawer,
  Select,
} from "@/components/ui";
import {
  PROXY_SHELL_TEMPLATES,
  buildLanProxyQrPayload,
  buildProxyEnvSnippet,
  type ProxyShellTemplateId,
} from "@/lib/proxyEnvTemplates";
import { showErrorToast } from "@/lib/toast";
import {
  applyCliProxy,
  clearCliProxy,
  getNetworkSensor,
  listLanAddresses,
  runEgressDiagnostics,
} from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { DiagnosticEgressIpStage, LanAddress, NetworkSensorStatus } from "@/types/vanta";

type CopyKey = "snippet" | "http" | "socks5";

const CLI_TOOL_LABEL_KEYS = {
  git: "toolkit.cli.tools.git",
  npm: "toolkit.cli.tools.npm",
  docker: "toolkit.cli.tools.docker",
  homebrew: "toolkit.cli.tools.homebrew",
} as const;

type CliToolId = keyof typeof CLI_TOOL_LABEL_KEYS;

const CLI_STATE_LABEL_KEYS = {
  off: "toolkit.cli.state.off",
  synced: "toolkit.cli.state.synced",
  external: "toolkit.cli.state.external",
  unsupported: "toolkit.cli.state.unsupported",
} as const;

interface ProxyToolkitDrawerProps {
  open: boolean;
  onClose: () => void;
}

export function ProxyToolkitDrawer({ open, onClose }: ProxyToolkitDrawerProps) {
  const { t } = useTranslation();
  const mixedPort = useAppStore((s) => s.mixedPort);
  const allowLan = useAppStore((s) => s.allowLan);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const pushToast = useAppStore((s) => s.pushToast);

  const [template, setTemplate] = useState<ProxyShellTemplateId>("sh");
  const [selectedHost, setSelectedHost] = useState("127.0.0.1");
  const [lanAddresses, setLanAddresses] = useState<LanAddress[]>([]);
  const [selectedLanIp, setSelectedLanIp] = useState("");
  const [loadingLan, setLoadingLan] = useState(false);
  const [qrDataUrl, setQrDataUrl] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState<CopyKey | null>(null);
  const [sensor, setSensor] = useState<NetworkSensorStatus | null>(null);
  const [sensorLoading, setSensorLoading] = useState(false);
  const [toolBusy, setToolBusy] = useState<string | null>(null);
  const [egress, setEgress] = useState<DiagnosticEgressIpStage | null>(null);
  const [egressLoading, setEgressLoading] = useState(false);
  const refreshSeqRef = useRef(0);
  const lanActiveRef = useRef(open && allowLan);
  const sensorSeqRef = useRef(0);
  const egressSeqRef = useRef(0);

  useEffect(() => {
    lanActiveRef.current = open && allowLan;
    if (!open || !allowLan) {
      refreshSeqRef.current += 1;
      setLoadingLan(false);
    }
  }, [open, allowLan]);

  const refreshLan = useCallback(async () => {
    const seq = ++refreshSeqRef.current;
    setLoadingLan(true);
    try {
      const list = await listLanAddresses();
      if (refreshSeqRef.current !== seq || !lanActiveRef.current) return;
      setLanAddresses(list);
      setSelectedLanIp((prev) =>
        prev && list.some((a) => a.ip === prev) ? prev : (list[0]?.ip ?? "")
      );
      // A refreshed LAN list can drop the previously chosen address; never
      // leave the env snippet pointing at a host that is no longer offered.
      setSelectedHost((prev) =>
        prev === "127.0.0.1" || list.some((a) => a.ip === prev) ? prev : "127.0.0.1"
      );
    } catch (err) {
      if (refreshSeqRef.current !== seq || !lanActiveRef.current) return;
      showErrorToast(pushToast, t("toolkit.lan.loadFailed"), err);
    } finally {
      if (refreshSeqRef.current === seq) {
        setLoadingLan(false);
      }
    }
  }, [pushToast, t]);

  useEffect(() => {
    if (!open || !allowLan) return;
    void refreshLan();
  }, [open, allowLan, refreshLan]);

  const refreshSensor = useCallback(async () => {
    const seq = ++sensorSeqRef.current;
    setSensorLoading(true);
    try {
      const status = await getNetworkSensor();
      if (seq !== sensorSeqRef.current) return;
      setSensor(status);
    } catch (err) {
      if (seq !== sensorSeqRef.current) return;
      showErrorToast(pushToast, t("toolkit.sensor.loadFailed"), err);
    } finally {
      if (seq === sensorSeqRef.current) setSensorLoading(false);
    }
  }, [pushToast, t]);

  useEffect(() => {
    if (!open) {
      sensorSeqRef.current += 1;
      egressSeqRef.current += 1;
      setSensor(null);
      setSensorLoading(false);
      setToolBusy(null);
      setEgress(null);
      setEgressLoading(false);
      return;
    }
    void refreshSensor();
  }, [open, refreshSensor]);

  const handleApplyTool = async (toolId: string) => {
    const labelKey = CLI_TOOL_LABEL_KEYS[toolId as CliToolId];
    const label = labelKey ? t(labelKey) : toolId;
    sensorSeqRef.current += 1;
    setSensorLoading(false);
    setToolBusy(toolId);
    try {
      const next = await applyCliProxy(toolId, selectedHost);
      if (!next) return;
      setSensor(next);
      pushToast({ title: t("toolkit.cli.applySuccess", { tool: label }), variant: "success" });
    } catch (err) {
      showErrorToast(pushToast, t("toolkit.cli.applyFailed"), err);
    } finally {
      setToolBusy(null);
    }
  };

  const handleClearTool = async (toolId: string) => {
    const labelKey = CLI_TOOL_LABEL_KEYS[toolId as CliToolId];
    const label = labelKey ? t(labelKey) : toolId;
    sensorSeqRef.current += 1;
    setSensorLoading(false);
    setToolBusy(toolId);
    try {
      const next = await clearCliProxy(toolId);
      if (!next) return;
      setSensor(next);
      pushToast({ title: t("toolkit.cli.clearSuccess", { tool: label }), variant: "success" });
    } catch (err) {
      showErrorToast(pushToast, t("toolkit.cli.clearFailed"), err);
    } finally {
      setToolBusy(null);
    }
  };

  const handleEgressLookup = async () => {
    const seq = ++egressSeqRef.current;
    setEgress(null);
    setEgressLoading(true);
    try {
      const result = await runEgressDiagnostics();
      if (seq !== egressSeqRef.current) return;
      setEgress(result);
    } catch (err) {
      if (seq !== egressSeqRef.current) return;
      showErrorToast(pushToast, t("toolkit.sensor.egress.failed"), err);
    } finally {
      if (seq === egressSeqRef.current) setEgressLoading(false);
    }
  };

  useEffect(() => {
    if (!allowLan && selectedHost !== "127.0.0.1") {
      setSelectedHost("127.0.0.1");
    }
  }, [allowLan, selectedHost]);

  useEffect(() => {
    if (!copiedKey) return;
    const timer = window.setTimeout(() => setCopiedKey(null), 1500);
    return () => window.clearTimeout(timer);
  }, [copiedKey]);

  const snippet = useMemo(
    () => buildProxyEnvSnippet(template, selectedHost, mixedPort),
    [template, selectedHost, mixedPort]
  );

  const qrPayload = useMemo(
    () => (allowLan && selectedLanIp ? buildLanProxyQrPayload(selectedLanIp, mixedPort) : ""),
    [allowLan, selectedLanIp, mixedPort]
  );

  useEffect(() => {
    let cancelled = false;
    if (!open || !qrPayload) {
      setQrDataUrl(null);
      return;
    }
    void QRCode.toDataURL(qrPayload, { width: 168, margin: 1 })
      .then((url) => {
        if (!cancelled) setQrDataUrl(url);
      })
      .catch(() => {
        if (!cancelled) setQrDataUrl(null);
      });
    return () => {
      cancelled = true;
    };
  }, [open, qrPayload]);

  const handleCopyText = async (text: string, key: CopyKey, successTitle: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      pushToast({ title: successTitle, variant: "success" });
    } catch (err) {
      showErrorToast(pushToast, t("toolkit.copyFailed"), err);
    }
  };

  const lanEndpoints: Array<{ key: Exclude<CopyKey, "snippet">; label: string; value: string }> =
    selectedLanIp
      ? [
          { key: "http", label: "HTTP / Mixed", value: `${selectedLanIp}:${mixedPort}` },
          { key: "socks5", label: "SOCKS5", value: `socks5://${selectedLanIp}:${mixedPort}` },
        ]
      : [];

  const egressText = egress
    ? egress.error
      ? egress.error
      : [
          egress.ip ?? "—",
          egress.asn !== null
            ? `AS${egress.asn}${egress.asnOrg ? ` ${egress.asnOrg}` : ""}`
            : !egress.asnDbAvailable
              ? t("targetDiagnostics.egress.asnMissing")
              : null,
        ]
          .filter((part): part is string => Boolean(part))
          .join(" · ")
    : null;

  const tunActive = Boolean(
    sensor?.tun.coreRunning && sensor.tun.runtimeEnabled && sensor.tun.interfaceFound
  );

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("toolkit.title")}
      trailing={
        <Badge mono variant="neutral">
          :{mixedPort}
        </Badge>
      }
      closeLabel={t("toolkit.closeLabel")}
      className="max-w-md"
    >
      <DrawerSections>
        <DrawerSection
          title={t("toolkit.envSection.title")}
          description={t("toolkit.envSection.description")}
          className="space-y-3"
        >
          <div className="grid grid-cols-2 gap-2.5">
            <FormField label={t("toolkit.envSection.templateLabel")}>
              <Select
                size="sm"
                aria-label={t("toolkit.envSection.templateLabel")}
                value={template}
                onChange={(e) => setTemplate(e.target.value as ProxyShellTemplateId)}
              >
                {PROXY_SHELL_TEMPLATES.map((opt) => (
                  <option key={opt.id} value={opt.id}>
                    {t(opt.labelKey)}
                  </option>
                ))}
              </Select>
            </FormField>
            <FormField label={t("toolkit.envSection.hostLabel")}>
              <Select
                size="sm"
                mono
                aria-label={t("toolkit.envSection.hostLabel")}
                value={selectedHost}
                onChange={(e) => setSelectedHost(e.target.value)}
              >
                <option value="127.0.0.1">127.0.0.1</option>
                {allowLan &&
                  lanAddresses.map((addr) => (
                    <option key={addr.ip} value={addr.ip}>
                      {addr.ip} ({addr.interface})
                    </option>
                  ))}
              </Select>
            </FormField>
          </div>

          <div className="overflow-hidden rounded-lg border border-line bg-canvas">
            <div className="px-3.5 py-3">
              <Num
                as="pre"
                className="m-0 overflow-x-auto text-xs leading-relaxed break-words whitespace-pre-wrap text-fg select-text"
              >
                {snippet}
              </Num>
            </div>
            <div className="flex items-center justify-between gap-2 border-t border-line bg-subtle/40 px-3 py-2">
              <Num className="truncate text-caption text-fg-muted">
                {selectedHost}:{mixedPort}
              </Num>
              <Button
                size="xs"
                variant="primary"
                onClick={() => void handleCopyText(snippet, "snippet", t("toolkit.copied"))}
              >
                <Icon icon={copiedKey === "snippet" ? Check : Copy} size="xs" />
                {copiedKey === "snippet" ? t("toolkit.copied") : t("toolkit.copy")}
              </Button>
            </div>
          </div>
        </DrawerSection>

        <DrawerSection
          title={t("toolkit.sensor.title")}
          description={t("toolkit.sensor.description")}
          badge={
            <Button
              size="icon-xs"
              variant="ghost"
              aria-label={t("toolkit.sensor.refreshAria")}
              disabled={sensorLoading || toolBusy !== null}
              onClick={() => void refreshSensor()}
            >
              <Icon
                icon={RefreshCw}
                size="xs"
                className={sensorLoading ? "animate-spin" : undefined}
              />
            </Button>
          }
          className="space-y-3 border-t border-line pt-6"
        >
          {!sensor ? (
            <p className="text-xs text-fg-muted">
              {sensorLoading ? t("toolkit.sensor.loading") : t("toolkit.sensor.unavailable")}
            </p>
          ) : (
            <>
              <div className="overflow-hidden rounded-lg border border-line bg-subtle/20 divide-y divide-line">
                <div className="flex items-center justify-between gap-2 px-3 py-2.5 text-xs">
                  <span className="shrink-0 text-fg-muted">
                    {t("toolkit.sensor.systemProxy.label")}
                  </span>
                  <div className="flex min-w-0 items-center gap-2">
                    <Num className="truncate text-fg">
                      {!sensor.systemProxy.available
                        ? t("toolkit.sensor.systemProxy.unavailable")
                        : sensor.systemProxy.enabled
                          ? `${sensor.systemProxy.host}:${sensor.systemProxy.port}`
                          : t("toolkit.sensor.systemProxy.off")}
                    </Num>
                    {sensor.systemProxy.available && sensor.systemProxy.enabled && (
                      <Badge variant={sensor.systemProxy.matchesVanta ? "success" : "warning"}>
                        {sensor.systemProxy.matchesVanta
                          ? t("toolkit.sensor.systemProxy.vanta")
                          : t("toolkit.sensor.systemProxy.other")}
                      </Badge>
                    )}
                  </div>
                </div>

                <div className="flex items-center justify-between gap-2 px-3 py-2.5 text-xs">
                  <span className="shrink-0 text-fg-muted">{t("toolkit.sensor.tun.label")}</span>
                  <div className="flex min-w-0 items-center gap-2">
                    <Num className="truncate text-fg">
                      {!sensor.tun.configured && !sensor.tun.runtimeEnabled
                        ? t("toolkit.sensor.tun.off")
                        : !sensor.tun.coreRunning
                          ? t("toolkit.sensor.tun.notRunning")
                          : sensor.tun.interfaceName
                            ? `${sensor.tun.interfaceName}${
                                sensor.tun.interfaceAddress
                                  ? ` · ${sensor.tun.interfaceAddress}`
                                  : ""
                              }`
                            : t("toolkit.sensor.tun.configuredNoIface")}
                    </Num>
                    <Badge
                      variant={
                        !sensor.tun.supported
                          ? "neutral"
                          : tunActive
                            ? "success"
                            : sensor.tun.configured
                              ? "warning"
                              : "neutral"
                      }
                    >
                      {!sensor.tun.supported
                        ? t("toolkit.sensor.tun.unsupported")
                        : tunActive
                          ? t("toolkit.sensor.tun.active")
                          : sensor.tun.configured
                            ? t("toolkit.sensor.tun.degraded")
                            : t("toolkit.sensor.tun.offBadge")}
                    </Badge>
                  </div>
                </div>

                <div className="flex items-start justify-between gap-2 px-3 py-2.5 text-xs">
                  <div className="min-w-0">
                    <div className="text-fg-muted">{t("toolkit.sensor.terminal.label")}</div>
                    <Num className="mt-0.5 block truncate text-caption text-fg-muted">
                      {sensor.terminal.rcPath ?? "—"}
                    </Num>
                  </div>
                  <div className="flex shrink-0 flex-wrap justify-end gap-1.5">
                    {sensor.terminal.managedBlock && (
                      <Badge variant="success">{t("toolkit.sensor.terminal.managed")}</Badge>
                    )}
                    {sensor.terminal.hasProxyExports && (
                      <Badge variant="warning">{t("toolkit.sensor.terminal.exports")}</Badge>
                    )}
                    {!sensor.terminal.managedBlock && !sensor.terminal.hasProxyExports && (
                      <Badge variant="neutral">{t("toolkit.sensor.terminal.none")}</Badge>
                    )}
                  </div>
                </div>
              </div>
              <p className="text-caption text-fg-muted">{t("toolkit.sensor.terminal.note")}</p>

              <div className="overflow-hidden rounded-lg border border-line bg-canvas">
                <div className="flex items-center justify-between gap-2 px-3 py-2.5">
                  <div className="min-w-0">
                    <div className="text-xs font-medium text-fg">
                      {t("toolkit.sensor.egress.label")}
                    </div>
                    {egressText && (
                      <Num className="mt-0.5 block break-all text-caption text-fg-secondary">
                        {egressText}
                      </Num>
                    )}
                  </div>
                  <Button
                    size="xs"
                    variant="secondary"
                    disabled={egressLoading}
                    onClick={() => void handleEgressLookup()}
                  >
                    <Icon
                      icon={egressLoading ? Loader2 : RefreshCw}
                      size="xs"
                      className={egressLoading ? "animate-spin" : undefined}
                    />
                    {egressLoading
                      ? t("toolkit.sensor.egress.querying")
                      : t("toolkit.sensor.egress.button")}
                  </Button>
                </div>
                <p className="border-t border-line px-3 py-2 text-caption text-fg-muted">
                  {t("toolkit.sensor.egress.privacyNote")}
                </p>
              </div>
            </>
          )}
        </DrawerSection>

        <DrawerSection
          title={t("toolkit.cli.title")}
          description={t("toolkit.cli.description")}
          className="space-y-3 border-t border-line pt-6"
        >
          {sensor?.ownershipError && (
            <InlineAlert variant="warning">{sensor.ownershipError}</InlineAlert>
          )}
          <div className="overflow-hidden rounded-lg border border-line bg-subtle/20 divide-y divide-line">
            {(sensor?.tools ?? []).map((tool) => {
              const labelKey = CLI_TOOL_LABEL_KEYS[tool.id as CliToolId];
              if (!labelKey) return null;
              const stateVariant =
                tool.state === "synced"
                  ? "success"
                  : tool.state === "external"
                    ? "warning"
                    : "neutral";
              return (
                <div key={tool.id} className="space-y-1.5 px-3 py-2.5">
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex min-w-0 items-center gap-2">
                      <span className="text-xs font-medium text-fg">{t(labelKey)}</span>
                      <Badge variant={stateVariant}>{t(CLI_STATE_LABEL_KEYS[tool.state])}</Badge>
                    </div>
                    <div className="flex shrink-0 items-center gap-1.5">
                      {tool.state !== "synced" && (
                        <Button
                          size="xs"
                          variant="secondary"
                          disabled={!tool.supported || toolBusy !== null || sensorLoading}
                          onClick={() => void handleApplyTool(tool.id)}
                        >
                          {t("toolkit.cli.apply")}
                        </Button>
                      )}
                      {tool.managed && (
                        <Button
                          size="xs"
                          variant="ghost"
                          disabled={toolBusy !== null || sensorLoading}
                          onClick={() => void handleClearTool(tool.id)}
                        >
                          {t("toolkit.cli.clear")}
                        </Button>
                      )}
                    </div>
                  </div>
                  <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-caption text-fg-muted">
                    {tool.httpProxy && <Num className="break-all">{tool.httpProxy}</Num>}
                    {tool.configPath && <Num className="break-all">{tool.configPath}</Num>}
                  </div>
                  {tool.detail && <p className="text-caption text-warning">{tool.detail}</p>}
                </div>
              );
            })}
            {!sensor && (
              <div className="px-3 py-2.5 text-xs text-fg-muted">
                {sensorLoading ? t("toolkit.sensor.loading") : t("toolkit.sensor.unavailable")}
              </div>
            )}
          </div>
          <p className="text-caption text-fg-muted">{t("toolkit.cli.note")}</p>
        </DrawerSection>

        <DrawerSection
          title={t("toolkit.lan.title")}
          description={t("toolkit.lan.description")}
          className="space-y-3 border-t border-line pt-6"
        >
          <div className="overflow-hidden rounded-lg border border-line bg-subtle/20">
            <DetailSwitchRow
              title={t("settings.network.allowLan.title")}
              description={!allowLan ? t("toolkit.lan.disabledHint") : undefined}
              checked={allowLan}
              onCheckedChange={(checked) => void updateSettings({ allowLan: checked })}
            />

            {allowLan && (
              <>
                <div className="flex items-center gap-2 border-t border-line px-3 py-2.5">
                  <Select
                    size="sm"
                    mono
                    aria-label={t("toolkit.lan.interfaceLabel")}
                    value={selectedLanIp}
                    onChange={(e) => setSelectedLanIp(e.target.value)}
                    disabled={lanAddresses.length === 0}
                  >
                    {lanAddresses.length === 0 ? (
                      <option value="">{t("toolkit.lan.noAddresses")}</option>
                    ) : (
                      lanAddresses.map((addr) => (
                        <option key={addr.ip} value={addr.ip}>
                          {addr.interface} · {addr.ip}
                        </option>
                      ))
                    )}
                  </Select>
                  <Button
                    size="icon"
                    variant="ghost"
                    aria-label={t("toolkit.lan.refreshAria")}
                    disabled={loadingLan}
                    onClick={() => void refreshLan()}
                  >
                    <Icon icon={RefreshCw} className={loadingLan ? "animate-spin" : undefined} />
                  </Button>
                </div>

                {selectedLanIp && (
                  <>
                    <div className="divide-y divide-line border-t border-line bg-canvas/50">
                      {lanEndpoints.map((endpoint) => (
                        <div
                          key={endpoint.key}
                          className="flex items-center justify-between gap-2 px-3 py-2 text-xs"
                        >
                          <span className="shrink-0 text-fg-muted">{endpoint.label}</span>
                          <div className="flex min-w-0 items-center gap-1.5">
                            <Num className="truncate font-medium text-fg select-text">
                              {endpoint.value}
                            </Num>
                            <Button
                              size="icon-xs"
                              variant="ghost"
                              aria-label={t("toolkit.lan.copyEndpointAria", {
                                label: endpoint.label,
                              })}
                              onClick={() =>
                                void handleCopyText(
                                  endpoint.value,
                                  endpoint.key,
                                  t("toolkit.lan.endpointCopied")
                                )
                              }
                            >
                              <Icon icon={copiedKey === endpoint.key ? Check : Copy} size="xs" />
                            </Button>
                          </div>
                        </div>
                      ))}
                    </div>

                    {qrDataUrl && (
                      <div className="flex flex-col items-center gap-2 border-t border-line px-3 py-4">
                        <img
                          src={qrDataUrl}
                          alt={t("toolkit.lan.qrAlt", { payload: qrPayload })}
                          width={168}
                          height={168}
                          className="rounded-lg border border-line bg-white p-2 shadow-xs"
                        />
                        <span className="text-caption text-fg-muted">
                          {t("toolkit.lan.qrNote")}
                        </span>
                      </div>
                    )}
                  </>
                )}
              </>
            )}
          </div>

          {allowLan && (
            <InlineAlert variant="warning">{t("toolkit.lan.securityWarning")}</InlineAlert>
          )}
        </DrawerSection>
      </DrawerSections>
    </RightDrawer>
  );
}
