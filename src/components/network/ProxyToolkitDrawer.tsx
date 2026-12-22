import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import QRCode from "qrcode";
import { Check, Copy, RefreshCw } from "lucide-react";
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
import { listLanAddresses } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { LanAddress } from "@/types/vanta";

type CopyKey = "snippet" | "http" | "socks5";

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
  const refreshSeqRef = useRef(0);
  const lanActiveRef = useRef(open && allowLan);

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
