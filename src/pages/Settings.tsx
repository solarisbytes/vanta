import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Search } from "lucide-react";
import { useTranslation } from "react-i18next";
import { EmptyState, PageContainer, PageHeader, SearchInput, TextButton } from "@/components/ui";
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
import { SubscriptionSection } from "@/components/settings/SubscriptionSection";
import { BackupSection } from "@/components/settings/BackupSection";
import { focusSettingsControl } from "@/components/settings/SettingsSection";
import {
  SettingsSearchContext,
  type SettingsSectionReport,
} from "@/components/settings/settingsSearch";
import { useAppStore } from "@/stores/useAppStore";

export function SettingsPage() {
  const { t } = useTranslation();
  const settingsSectionFocus = useAppStore((s) => s.settingsSectionFocus);
  const clearSettingsSectionFocus = useAppStore((s) => s.clearSettingsSectionFocus);
  const [query, setQuery] = useState("");
  const queryRef = useRef(query);
  queryRef.current = query;
  const [reports, setReports] = useState<Record<string, SettingsSectionReport>>({});
  const focusTimerRef = useRef<number | null>(null);

  useEffect(
    () => () => {
      if (focusTimerRef.current !== null) window.clearTimeout(focusTimerRef.current);
    },
    []
  );

  const reportVisibility = useCallback(
    (instanceId: string, report: SettingsSectionReport | null) => {
      setReports((previous) => {
        if (report === null) {
          if (!(instanceId in previous)) return previous;
          const next = { ...previous };
          delete next[instanceId];
          return next;
        }
        const current = previous[instanceId];
        if (current?.query === report.query && current.visible === report.visible) {
          return previous;
        }
        return { ...previous, [instanceId]: report };
      });
    },
    []
  );

  const clearFilter = useCallback(() => setQuery(""), []);

  const reportEntries = Object.values(reports);
  const currentReports = reportEntries.filter((entry) => entry.query === query.trim());
  const noMatches =
    query.trim() !== "" &&
    currentReports.length === reportEntries.length &&
    currentReports.length > 0 &&
    currentReports.every((entry) => !entry.visible);

  // Handle cross-page section deep-links (e.g. from Dashboard / Traffic / Connections).
  useEffect(() => {
    if (!settingsSectionFocus) return;
    clearSettingsSectionFocus();
    clearFilter();
    const targetId = `settings-${settingsSectionFocus}`;
    const focusTarget = () => {
      focusTimerRef.current = null;
      const target = document.getElementById(targetId);
      if (!target) return;
      if (target.tagName === "SECTION") {
        target.scrollIntoView({ block: "start" });
        const heading = target.querySelector<HTMLElement>("h2");
        if (heading) {
          heading.tabIndex = -1;
          heading.focus({ preventScroll: true });
        }
      } else {
        focusSettingsControl(targetId);
      }
    };
    if (queryRef.current === "") {
      focusTarget();
      return;
    }
    focusTimerRef.current = window.setTimeout(focusTarget, 0);
  }, [settingsSectionFocus, clearSettingsSectionFocus, clearFilter]);

  const sections = useMemo(
    () => (
      <div className="space-y-5">
        <AppearanceSection />
        <NetworkSection />
        <SubscriptionSection />
        <DnsProtectionSection />
        <EffectiveConfigSection />
        <AutomationSection />
        <GeodataSection />
        <LoggingSection />
        <DataSection />
        <GeneralSection />
        <SoftwareUpdateSection />
        <BackupSection />
      </div>
    ),
    []
  );

  const searchContext = useMemo(() => ({ query, reportVisibility }), [query, reportVisibility]);

  return (
    <PageContainer className="pb-6">
      <PageHeader
        title={t("settings.pageTitle")}
        actions={
          <SearchInput
            value={query}
            onChange={setQuery}
            placeholder={t("settings.search.placeholder")}
            ariaLabel={t("settings.search.ariaLabel")}
            size="sm"
            className="w-52"
          />
        }
      />
      <SettingsSearchContext.Provider value={searchContext}>
        {sections}
      </SettingsSearchContext.Provider>
      {noMatches ? (
        <EmptyState
          icon={Search}
          action={
            <TextButton tone="accent" onClick={clearFilter}>
              {t("settings.search.clear")}
            </TextButton>
          }
        >
          {t("settings.search.empty")}
        </EmptyState>
      ) : null}
    </PageContainer>
  );
}
