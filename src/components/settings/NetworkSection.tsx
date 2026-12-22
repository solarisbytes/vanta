import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ServiceModeControl } from "@/components/dashboard/ServiceModeControl";
import { SystemProxySwitch } from "@/components/systemProxy/SystemProxySwitch";
import { useAppStore } from "@/stores/useAppStore";
import { ProxyToolkitDrawer } from "@/components/network/ProxyToolkitDrawer";
import { BypassDrawer } from "./BypassDrawer";
import { CoreTuningDrawer } from "./CoreTuningDrawer";
import { PortDrawer } from "./PortDrawer";
import { SettingsSection } from "./SettingsSection";
import { SettingsDivider, SettingsRow, SettingsRowChevron, SettingsSwitchRow } from "./SettingsRow";
import { Num } from "@/components/ui";

export function NetworkSection() {
  const { t } = useTranslation();
  const tunEnabled = useAppStore((s) => s.tunEnabled);
  const tunSupported = useAppStore((s) => s.tunSupported);
  const toggleTun = useAppStore((s) => s.toggleTun);
  const serviceBusy = useAppStore((s) => s.serviceBusy);
  const mixedPort = useAppStore((s) => s.mixedPort);
  const controllerPort = useAppStore((s) => s.controllerPort);
  const allowLan = useAppStore((s) => s.allowLan);
  const ipv6 = useAppStore((s) => s.ipv6);
  const bypassList = useAppStore((s) => s.bypassList);
  const tunStack = useAppStore((s) => s.tunStack);
  const bypassEntries = useAppStore((s) => s.bypassEntries);
  const updateSettings = useAppStore((s) => s.updateSettings);

  const [portOpen, setPortOpen] = useState(false);
  const [bypassOpen, setBypassOpen] = useState(false);
  const [tuningOpen, setTuningOpen] = useState(false);
  const [toolkitOpen, setToolkitOpen] = useState(false);

  const bypassCount = bypassList
    .split(/[\n,]/)
    .map((s) => s.trim())
    .filter(Boolean).length;

  return (
    <>
      <SettingsSection label={t("settings.network.section")}>
        <SettingsRow title={t("settings.network.systemProxy.title")}>
          <SystemProxySwitch />
        </SettingsRow>

        <SettingsSwitchRow
          id="network-tun"
          title={t("settings.network.tun.title")}
          checked={tunEnabled}
          disabled={serviceBusy || !tunSupported}
          onCheckedChange={(v) => void toggleTun(v)}
        />
        {!tunSupported && (
          <div className="border-t border-line px-3 py-2 text-caption leading-4 text-fg-muted">
            {t("settings.network.tun.unsupported")}
          </div>
        )}

        <SettingsDivider>
          <ServiceModeControl />
        </SettingsDivider>

        <SettingsSwitchRow
          title={t("settings.network.allowLan.title")}
          checked={allowLan}
          onCheckedChange={(v) => void updateSettings({ allowLan: v })}
        />

        <SettingsRow
          id="network-dev-toolkit"
          title={t("settings.network.toolkit.title")}
          description={t("settings.network.toolkit.description")}
          onClick={() => setToolkitOpen(true)}
        >
          <SettingsRowChevron />
        </SettingsRow>

        <SettingsSwitchRow
          id="network-ipv6"
          title="IPv6"
          checked={ipv6}
          onCheckedChange={(v) => void updateSettings({ ipv6: v })}
        />

        <SettingsRow
          title={t("settings.network.mixedPort.title")}
          onClick={() => setPortOpen(true)}
        >
          <div className="flex shrink-0 items-center gap-1.5 text-xs text-fg-muted">
            <Num className="text-fg">{mixedPort}</Num>
            <SettingsRowChevron />
          </div>
        </SettingsRow>

        <SettingsRow title={t("settings.network.bypass.title")} onClick={() => setBypassOpen(true)}>
          <div className="flex shrink-0 items-center gap-1.5 text-xs text-fg-muted">
            <Num>{t("settings.network.bypass.ruleCount", { count: bypassCount })}</Num>
            <SettingsRowChevron />
          </div>
        </SettingsRow>

        <SettingsRow
          id="network-core-tuning"
          title={t("settings.network.coreTuning.title")}
          description={t("settings.network.coreTuning.description")}
          onClick={() => setTuningOpen(true)}
        >
          <div className="flex shrink-0 items-center gap-1.5 text-xs text-fg-muted">
            <Num>
              {t("settings.network.coreTuning.summary", {
                stack: tunStack,
                count: bypassEntries.length,
              })}
            </Num>
            <SettingsRowChevron />
          </div>
        </SettingsRow>
      </SettingsSection>

      <PortDrawer
        open={portOpen}
        currentPort={mixedPort}
        currentControllerPort={controllerPort}
        onClose={() => setPortOpen(false)}
      />
      <BypassDrawer open={bypassOpen} onClose={() => setBypassOpen(false)} />
      <CoreTuningDrawer open={tuningOpen} onClose={() => setTuningOpen(false)} />
      <ProxyToolkitDrawer open={toolkitOpen} onClose={() => setToolkitOpen(false)} />
    </>
  );
}
