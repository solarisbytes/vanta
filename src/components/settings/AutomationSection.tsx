import { useTranslation } from "react-i18next";
import { Button, CONTROL_MIN_WIDTH_CLASS, Select } from "@/components/ui";
import { useAppStore } from "@/stores/useAppStore";
import { SettingsSection } from "./SettingsSection";
import { SettingsRow, SettingsSwitchRow } from "./SettingsRow";
import {
  INTERVAL_OPTIONS_BACKUP,
  INTERVAL_OPTIONS_STANDARD,
  INTERVAL_OPTIONS_PROFILE,
  IntervalSelect,
} from "./IntervalSelect";
import { useBackupConfig } from "./backup/useBackupConfig";

export function AutomationSection() {
  const { t } = useTranslation();
  const autoTestOnStartup = useAppStore((s) => s.autoTestOnStartup);
  const autoTestOnEnter = useAppStore((s) => s.autoTestOnEnter);
  const autoTestIntervalMin = useAppStore((s) => s.autoTestIntervalMin);
  const autoSelectFastest = useAppStore((s) => s.autoSelectFastest);
  const autoFailoverEnabled = useAppStore((s) => s.autoFailoverEnabled);
  const autoUpdateProfiles = useAppStore((s) => s.autoUpdateProfiles);
  const profileUpdateIntervalHours = useAppStore((s) => s.profileUpdateIntervalHours);
  const coreAutoUpdate = useAppStore((s) => s.coreAutoUpdate);
  const coreUpdateIntervalHours = useAppStore((s) => s.coreUpdateIntervalHours);
  const remoteRulesAutoUpdate = useAppStore((s) => s.remoteRulesAutoUpdate);
  const remoteRulesUpdateIntervalHours = useAppStore((s) => s.remoteRulesUpdateIntervalHours);
  const coreUpdating = useAppStore((s) => s.coreUpdating);
  const updateCore = useAppStore((s) => s.updateCore);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const backup = useBackupConfig(t);

  return (
    <SettingsSection label={t("settings.automation.section")}>
      <SettingsSwitchRow
        title={t("settings.automation.autoTestOnStartup.title")}
        checked={autoTestOnStartup}
        onCheckedChange={(v) => void updateSettings({ autoTestOnStartup: v })}
      />

      <SettingsSwitchRow
        title={t("settings.automation.autoTestOnEnter.title")}
        checked={autoTestOnEnter}
        onCheckedChange={(v) => void updateSettings({ autoTestOnEnter: v })}
      />

      <SettingsSwitchRow
        title={t("settings.automation.autoSelectFastest.title")}
        checked={autoSelectFastest}
        onCheckedChange={(v) => void updateSettings({ autoSelectFastest: v })}
      />

      <SettingsSwitchRow
        title={t("settings.automation.autoFailoverEnabled.title")}
        description={t("settings.automation.autoFailoverEnabled.description")}
        checked={autoFailoverEnabled}
        onCheckedChange={(v) => void updateSettings({ autoFailoverEnabled: v })}
      />

      <SettingsRow title={t("settings.automation.scheduledTest.title")}>
        <Select
          className="w-auto shrink-0"
          aria-label={t("settings.automation.scheduledTest.ariaLabel")}
          value={String(autoTestIntervalMin)}
          onChange={(e) => void updateSettings({ autoTestIntervalMin: Number(e.target.value) })}
        >
          <option value="0">{t("settings.automation.scheduledTest.options.off")}</option>
          <option value="15">
            {t("settings.automation.scheduledTest.options.every15Minutes")}
          </option>
          <option value="30">
            {t("settings.automation.scheduledTest.options.every30Minutes")}
          </option>
          <option value="60">{t("settings.automation.scheduledTest.options.hourly")}</option>
          <option value="120">{t("settings.automation.scheduledTest.options.every2Hours")}</option>
        </Select>
      </SettingsRow>

      <SettingsSwitchRow
        title={t("settings.automation.autoUpdateProfiles.title")}
        checked={autoUpdateProfiles}
        onCheckedChange={(v) => void updateSettings({ autoUpdateProfiles: v })}
      />

      <SettingsRow title={t("settings.automation.profileUpdateInterval.title")}>
        <IntervalSelect
          ariaLabel={t("settings.automation.profileUpdateInterval.title")}
          disabled={!autoUpdateProfiles}
          value={profileUpdateIntervalHours}
          options={INTERVAL_OPTIONS_PROFILE}
          onChange={(value) => void updateSettings({ profileUpdateIntervalHours: value })}
        />
      </SettingsRow>

      <SettingsSwitchRow
        title={t("settings.automation.coreAutoUpdate.title")}
        description={t("settings.automation.coreAutoUpdate.description")}
        checked={coreAutoUpdate}
        onCheckedChange={(v) => void updateSettings({ coreAutoUpdate: v })}
      />

      <SettingsRow title={t("settings.automation.coreUpdateInterval.title")}>
        <IntervalSelect
          ariaLabel={t("settings.automation.coreUpdateInterval.title")}
          disabled={!coreAutoUpdate}
          value={coreUpdateIntervalHours}
          options={INTERVAL_OPTIONS_STANDARD}
          onChange={(value) => void updateSettings({ coreUpdateIntervalHours: value })}
        />
      </SettingsRow>

      <SettingsSwitchRow
        title={t("settings.automation.remoteRulesAutoUpdate.title")}
        checked={remoteRulesAutoUpdate}
        onCheckedChange={(v) => void updateSettings({ remoteRulesAutoUpdate: v })}
      />

      <SettingsRow title={t("settings.automation.remoteRulesUpdateInterval.title")}>
        <IntervalSelect
          ariaLabel={t("settings.automation.remoteRulesUpdateInterval.title")}
          disabled={!remoteRulesAutoUpdate}
          value={remoteRulesUpdateIntervalHours}
          options={INTERVAL_OPTIONS_STANDARD}
          onChange={(value) => void updateSettings({ remoteRulesUpdateIntervalHours: value })}
        />
      </SettingsRow>

      <SettingsSwitchRow
        title={t("settings.backup.backup.autoBackup.title")}
        checked={backup.autoBackup}
        disabled={!backup.anyChannelReady && !backup.autoBackup}
        onCheckedChange={backup.changeAutoBackup}
      />

      <SettingsRow title={t("settings.backup.backup.intervalLabel")}>
        <IntervalSelect
          ariaLabel={t("settings.backup.backup.intervalAriaLabel")}
          disabled={!backup.autoBackup}
          value={backup.intervalHours}
          options={INTERVAL_OPTIONS_BACKUP}
          onChange={backup.changeIntervalHours}
        />
      </SettingsRow>

      <SettingsRow title={t("settings.backup.backup.keepSnapshots")}>
        <Select
          className="w-auto shrink-0"
          aria-label={t("settings.backup.backup.keepSnapshotsAriaLabel")}
          value={String(backup.keepSnapshots)}
          onChange={(event) => backup.changeKeepSnapshots(Number(event.target.value))}
        >
          {[1, 2, 3, 5, 10].map((count) => (
            <option key={count} value={String(count)}>
              {t("settings.backup.backup.keepSnapshotsOption", { count })}
            </option>
          ))}
          {![1, 2, 3, 5, 10].includes(backup.keepSnapshots) && (
            <option value={String(backup.keepSnapshots)}>
              {t("settings.backup.backup.keepSnapshotsOption", {
                count: backup.keepSnapshots,
              })}
            </option>
          )}
        </Select>
      </SettingsRow>

      <SettingsRow title={t("settings.automation.version.title")}>
        <Button
          variant="secondary"
          className={CONTROL_MIN_WIDTH_CLASS}
          disabled={coreUpdating}
          onClick={() => void updateCore()}
        >
          {coreUpdating
            ? t("settings.automation.actions.updating")
            : t("settings.automation.actions.checkUpdates")}
        </Button>
      </SettingsRow>
    </SettingsSection>
  );
}
