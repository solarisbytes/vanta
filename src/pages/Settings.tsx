import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { PageContainer, PageHeader } from "@/components/ui";
import { AppearanceSection } from "@/components/settings/AppearanceSection";
import { AutomationSection } from "@/components/settings/AutomationSection";
import { DataSection } from "@/components/settings/DataSection";
import { DnsProtectionSection } from "@/components/settings/DnsProtectionSection";
import { EffectiveConfigSection } from "@/components/settings/EffectiveConfigSection";
import { GeneralSection } from "@/components/settings/GeneralSection";
import { GeodataSection } from "@/components/settings/GeodataSection";
import { LoggingSection } from "@/components/settings/LoggingSection";
import { NetworkSection } from "@/components/settings/NetworkSection";
import { SoftwareUpdateSection } from "@/components/settings/SoftwareUpdateSection";
import { BackupSection } from "@/components/settings/BackupSection";
import { useAppStore } from "@/stores/useAppStore";

export function SettingsPage() {
  const { t } = useTranslation();
  const settingsSectionFocus = useAppStore((s) => s.settingsSectionFocus);
  const clearSettingsSectionFocus = useAppStore((s) => s.clearSettingsSectionFocus);

  // Handle cross-page section deep-links (e.g. from Dashboard / Traffic).
  useEffect(() => {
    if (!settingsSectionFocus) return;
    clearSettingsSectionFocus();
    const target = document.getElementById(`settings-${settingsSectionFocus}`);
    if (!target) return;
    target.scrollIntoView({ block: "start" });
    const heading = target.querySelector<HTMLElement>("h2");
    if (heading) {
      heading.tabIndex = -1;
      heading.focus({ preventScroll: true });
    }
  }, [settingsSectionFocus, clearSettingsSectionFocus]);

  return (
    <PageContainer className="space-y-5 pb-6">
      <PageHeader title={t("settings.pageTitle")} />
      <AppearanceSection />
      <NetworkSection />
      <DnsProtectionSection />
      <EffectiveConfigSection />
      <AutomationSection />
      <GeodataSection />
      <LoggingSection />
      <DataSection />
      <GeneralSection />
      <SoftwareUpdateSection />
      <BackupSection />
    </PageContainer>
  );
}
