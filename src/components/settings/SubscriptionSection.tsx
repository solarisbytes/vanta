import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Num } from "@/components/ui";
import { useAppStore } from "@/stores/useAppStore";
import { InfoNodeBlocklistDrawer } from "./InfoNodeBlocklistDrawer";
import { SettingsSection } from "./SettingsSection";
import { SettingsRow, SettingsRowChevron, SettingsSwitchRow } from "./SettingsRow";

export function SubscriptionSection() {
  const { t } = useTranslation();
  const filterInfoNodes = useAppStore((s) => s.filterInfoNodes);
  const infoNodeBlocklist = useAppStore((s) => s.infoNodeBlocklist);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const [blocklistOpen, setBlocklistOpen] = useState(false);

  return (
    <>
      <SettingsSection label={t("settings.subscription.section")} id="settings-subscription">
        <SettingsSwitchRow
          id="settings-filter-info-nodes"
          title={t("settings.subscription.filterInfoNodes.title")}
          description={t("settings.subscription.filterInfoNodes.description")}
          checked={filterInfoNodes}
          onCheckedChange={(v) => void updateSettings({ filterInfoNodes: v })}
        />
        <SettingsRow
          id="settings-info-node-blocklist"
          title={t("settings.subscription.blocklist.title")}
          onClick={() => setBlocklistOpen(true)}
        >
          <div className="flex shrink-0 items-center gap-1.5 text-xs text-fg-muted">
            <Num>
              {t("settings.subscription.blocklist.count", { count: infoNodeBlocklist.length })}
            </Num>
            <SettingsRowChevron />
          </div>
        </SettingsRow>
      </SettingsSection>
      <InfoNodeBlocklistDrawer open={blocklistOpen} onClose={() => setBlocklistOpen(false)} />
    </>
  );
}
