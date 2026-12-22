import { useCallback, useEffect, useMemo, useState } from "react";
import QRCode from "qrcode";
import { Check, Copy, RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Button,
  DrawerSection,
  DrawerSections,
  EmptyState,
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

export function ProxyToolkitDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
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
  const [copied, setCopied] = useState(false);

  const refreshLan = useCallback(async () => {
    setLoadingLan(true);
    try {
      const list = await listLanAddresses();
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
      showErrorToast(pushToast, t("toolkit.lan.loadFailed"), err);
    } finally {
      setLoadingLan(false);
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
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 1500);
    return () => window.clearTimeout(timer);
  }, [copied]);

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

  const handleCopySnippet = async () => {
    try {
      await navigator.clipboard.writeText(snippet);
      setCopied(true);
      pushToast({ title: t("toolkit.copied"), variant: "success" });
    } catch (err) {
      showErrorToast(pushToast, t("toolkit.copyFailed"), err);
    }
  };

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("toolkit.title")}
      closeLabel={t("toolkit.closeLabel")}
      className="max-w-md"
    >
      <DrawerSections>
        <DrawerSection
          title={t("toolkit.envSection.title")}
          description={t("toolkit.envSection.description")}
        >
          <div className="grid grid-cols-2 gap-2">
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
          </div>
          <Num
            as="pre"
            className="m-0 overflow-x-auto rounded-md border border-line bg-subtle/40 p-3 text-caption leading-relaxed break-all whitespace-pre-wrap text-fg select-text"
          >
            {snippet}
          </Num>
          <div>
            <Button size="sm" variant="secondary" onClick={() => void handleCopySnippet()}>
              <Icon icon={copied ? Check : Copy} />
              {copied ? t("toolkit.copied") : t("toolkit.copy")}
            </Button>
          </div>
        </DrawerSection>

        <DrawerSection title={t("toolkit.lan.title")} description={t("toolkit.lan.description")}>
          {!allowLan ? (
            <EmptyState
              className="border border-line rounded-md py-6"
              action={
                <Button
                  size="sm"
                  variant="primary"
                  onClick={() => void updateSettings({ allowLan: true })}
                >
                  {t("toolkit.lan.enable")}
                </Button>
              }
            >
              {t("toolkit.lan.disabledHint")}
            </EmptyState>
          ) : (
            <div className="space-y-3">
              <div className="flex items-center gap-2">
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
                <div className="space-y-3 rounded-md border border-line bg-subtle/30 p-3">
                  <div className="space-y-1 text-xs">
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-fg-muted">HTTP / Mixed</span>
                      <Num className="font-medium text-fg">
                        {selectedLanIp}:{mixedPort}
                      </Num>
                    </div>
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-fg-muted">SOCKS5</span>
                      <Num className="font-medium text-fg">
                        socks5://{selectedLanIp}:{mixedPort}
                      </Num>
                    </div>
                  </div>
                  {qrDataUrl && (
                    <div className="flex flex-col items-center gap-2 pt-1">
                      <img
                        src={qrDataUrl}
                        alt={t("toolkit.lan.qrAlt", { payload: qrPayload })}
                        width={168}
                        height={168}
                        className="rounded border border-line bg-white p-1"
                      />
                      <span className="text-caption text-fg-muted">{t("toolkit.lan.qrNote")}</span>
                    </div>
                  )}
                </div>
              )}

              <InlineAlert variant="warning">{t("toolkit.lan.securityWarning")}</InlineAlert>
            </div>
          )}
        </DrawerSection>
      </DrawerSections>
    </RightDrawer>
  );
}
