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
import { BackupSection } from "@/components/settings/BackupSection";
import { focusSettingsControl } from "@/components/settings/SettingsSection";
import { applySettingsSearch } from "@/components/settings/settingsSearch";
import { useAppStore } from "@/stores/useAppStore";

export function SettingsPage() {
  const { t } = useTranslation();
  const settingsSectionFocus = useAppStore((s) => s.settingsSectionFocus);
  const clearSettingsSectionFocus = useAppStore((s) => s.clearSettingsSectionFocus);
  const [query, setQuery] = useState("");
  const [noMatches, setNoMatches] = useState(false);
  const sectionsRef = useRef<HTMLDivElement>(null);

  const runSearch = useCallback((value: string) => {
    const root = sectionsRef.current;
    if (!root) return;
    const active = value.trim() !== "";
    setNoMatches(active && !applySettingsSearch(root, value));
  }, []);

  const clearFilter = useCallback(() => {
    setQuery("");
    const root = sectionsRef.current;
    if (root) applySettingsSearch(root, "");
  }, []);

  // Re-apply the filter when the query changes or section content changes
  // (async-loaded status blocks, conditional rows).
  useEffect(() => {
    runSearch(query);
    const root = sectionsRef.current;
    if (!root || !query.trim()) return;
    const observer = new MutationObserver(() => runSearch(query));
    observer.observe(root, { childList: true, subtree: true, characterData: true });
    return () => observer.disconnect();
  }, [query, runSearch]);

  // Handle cross-page section deep-links (e.g. from Dashboard / Traffic / Connections).
  useEffect(() => {
    if (!settingsSectionFocus) return;
    clearSettingsSectionFocus();
    clearFilter();
    const targetId = `settings-${settingsSectionFocus}`;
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
  }, [settingsSectionFocus, clearSettingsSectionFocus, clearFilter]);

  // Keep the section elements referentially stable so typing in the search box
  // only re-renders the search controls, not every settings section. Sections
  // still re-render on their own store/i18n subscriptions.
  const sections = useMemo(
    () => (
      <div ref={sectionsRef} className="space-y-5">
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
      </div>
    ),
    []
  );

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
      {sections}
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
