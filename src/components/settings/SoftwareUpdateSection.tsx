import { Download, RefreshCw, RotateCcw } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button, CONTROL_MIN_WIDTH_CLASS, Icon, Num, SectionLabel } from "@/components/ui";
import { cn } from "@/lib/cn";
import { formatBytes, formatDateTime, formatRelativeTime } from "@/lib/format";
import { useAppStore } from "@/stores/useAppStore";
import { SettingsSection } from "./SettingsSection";
import { SettingsRow, SettingsSwitchRow } from "./SettingsRow";
import { INTERVAL_OPTIONS_STANDARD, IntervalSelect } from "./IntervalSelect";

export function SoftwareUpdateSection() {
  const { t } = useTranslation();
  const appUpdateStatus = useAppStore((s) => s.appUpdateStatus);
  const appUpdateChecking = useAppStore((s) => s.appUpdateChecking);
  const appUpdateInstalling = useAppStore((s) => s.appUpdateInstalling);
  const appUpdateProgress = useAppStore((s) => s.appUpdateProgress);
  const checkAppUpdate = useAppStore((s) => s.checkAppUpdate);
  const installAppUpdate = useAppStore((s) => s.installAppUpdate);
  const restartApp = useAppStore((s) => s.restartApp);
  const appAutoCheck = useAppStore((s) => s.appAutoCheck);
  const appAutoCheckIntervalHours = useAppStore((s) => s.appAutoCheckIntervalHours);
  const updateSettings = useAppStore((s) => s.updateSettings);

  const currentVersion = appUpdateStatus?.currentVersion;
  const latestVersion = appUpdateStatus?.latestVersion;
  const updateAvailable = appUpdateStatus?.updateAvailable ?? false;
  const restartRequired = appUpdateStatus?.restartRequired ?? false;
  const lastCheckedAt = appUpdateStatus?.lastCheckedAt ?? 0;
  const progressStage = appUpdateProgress?.stage;
  const percent =
    appUpdateProgress?.total && appUpdateProgress.total > 0
      ? Math.min(100, Math.round((appUpdateProgress.downloaded / appUpdateProgress.total) * 100))
      : null;

  let statusLabel: string;
  if (appUpdateChecking) {
    statusLabel = t("settings.softwareUpdate.status.checking");
  } else if (appUpdateInstalling) {
    statusLabel =
      progressStage === "installing"
        ? t("settings.softwareUpdate.status.installing")
        : t("settings.softwareUpdate.status.downloading");
  } else if (restartRequired) {
    statusLabel = t("settings.softwareUpdate.status.restartRequired");
  } else if (updateAvailable) {
    statusLabel = t("settings.softwareUpdate.status.available", {
      version: latestVersion ?? "",
    });
  } else if (lastCheckedAt > 0) {
    statusLabel = t("settings.softwareUpdate.status.upToDate");
  } else {
    statusLabel = t("settings.softwareUpdate.status.notChecked");
  }

  const actionable = updateAvailable || restartRequired;
  const releaseNotes = appUpdateStatus?.releaseNotes;
  const releaseDate = appUpdateStatus?.releaseDate;

  return (
    <SettingsSection label={t("settings.softwareUpdate.section")} id="settings-software-update">
      <SettingsRow title={t("settings.softwareUpdate.currentVersion")}>
        <Num className="text-xs text-fg">{currentVersion ? `v${currentVersion}` : "—"}</Num>
      </SettingsRow>

      <SettingsRow title={t("settings.softwareUpdate.status.title")}>
        <div className="min-w-0 text-right">
          <div
            className={cn(
              "flex items-center justify-end gap-1.5 text-xs",
              actionable ? "text-fg" : "text-fg-secondary"
            )}
          >
            {actionable && !appUpdateChecking && !appUpdateInstalling && (
              <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-accent" aria-hidden="true" />
            )}
            <span className="truncate">{statusLabel}</span>
          </div>
          {lastCheckedAt > 0 && !appUpdateChecking && !appUpdateInstalling && !restartRequired && (
            <div className="mt-0.5 text-caption text-fg-muted">
              {t("settings.softwareUpdate.lastChecked", {
                time: formatRelativeTime(lastCheckedAt),
              })}
            </div>
          )}
        </div>
      </SettingsRow>

      {updateAvailable && !restartRequired && (releaseNotes || releaseDate) && (
        <div className="border-t border-line px-3 py-3">
          <div className="mb-1.5 flex items-center justify-between gap-3">
            <SectionLabel as="span">{t("settings.softwareUpdate.releaseNotes")}</SectionLabel>
            {releaseDate != null && releaseDate > 0 && (
              <Num className="text-caption text-fg-muted">
                {t("settings.softwareUpdate.releaseDate", {
                  date: formatDateTime(releaseDate * 1000, "short"),
                })}
              </Num>
            )}
          </div>
          {releaseNotes && (
            <p className="line-clamp-4 whitespace-pre-line text-xs leading-relaxed text-fg-secondary">
              {releaseNotes}
            </p>
          )}
        </div>
      )}

      {appUpdateInstalling && (
        <div className="border-t border-line px-3 py-3" role="status" aria-live="polite">
          <div className="mb-1.5 flex items-center justify-between gap-3 text-caption text-fg-muted">
            <span>
              {progressStage === "installing"
                ? t("settings.softwareUpdate.status.installing")
                : t("settings.softwareUpdate.status.downloading")}
            </span>
            {progressStage !== "installing" && (
              <Num>
                {percent !== null
                  ? `${percent}% · ${formatBytes(appUpdateProgress?.downloaded ?? 0)}`
                  : formatBytes(appUpdateProgress?.downloaded ?? 0)}
              </Num>
            )}
          </div>
          <div className="h-1.5 overflow-hidden rounded-full bg-subtle">
            <div
              className="h-full rounded-full bg-accent transition-[width] duration-200"
              style={{ width: `${progressStage === "installing" ? 100 : (percent ?? 35)}%` }}
            />
          </div>
        </div>
      )}

      <SettingsRow title={t("settings.softwareUpdate.actions.title")}>
        <div className="flex shrink-0 items-center gap-1.5">
          {restartRequired ? (
            <Button variant="primary" onClick={() => void restartApp()}>
              <Icon icon={RotateCcw} />
              {t("settings.softwareUpdate.actions.restart")}
            </Button>
          ) : updateAvailable ? (
            <>
              <Button
                variant="primary"
                disabled={appUpdateInstalling || appUpdateChecking}
                onClick={() => void installAppUpdate()}
              >
                {appUpdateInstalling ? (
                  <Icon icon={RefreshCw} className="animate-spin" />
                ) : (
                  <Icon icon={Download} />
                )}
                {appUpdateInstalling
                  ? t("settings.softwareUpdate.actions.installing")
                  : t("settings.softwareUpdate.actions.install")}
              </Button>
              <Button
                size="icon-md"
                variant="ghost"
                disabled={appUpdateInstalling || appUpdateChecking}
                title={t("settings.softwareUpdate.actions.check")}
                aria-label={t("settings.softwareUpdate.actions.check")}
                onClick={() => void checkAppUpdate()}
              >
                <Icon icon={RefreshCw} className={cn(appUpdateChecking && "animate-spin")} />
              </Button>
            </>
          ) : (
            <Button
              variant="secondary"
              className={CONTROL_MIN_WIDTH_CLASS}
              disabled={appUpdateChecking || appUpdateInstalling}
              onClick={() => void checkAppUpdate()}
            >
              {appUpdateChecking
                ? t("settings.softwareUpdate.actions.checking")
                : t("settings.softwareUpdate.actions.check")}
            </Button>
          )}
        </div>
      </SettingsRow>

      <SettingsSwitchRow
        title={t("settings.softwareUpdate.autoCheck.title")}
        checked={appAutoCheck}
        onCheckedChange={(value) => void updateSettings({ appAutoCheck: value })}
      />

      <SettingsRow title={t("settings.softwareUpdate.interval.title")}>
        <IntervalSelect
          ariaLabel={t("settings.softwareUpdate.interval.ariaLabel")}
          disabled={!appAutoCheck}
          value={appAutoCheckIntervalHours}
          options={INTERVAL_OPTIONS_STANDARD}
          onChange={(value) => void updateSettings({ appAutoCheckIntervalHours: value })}
        />
      </SettingsRow>
    </SettingsSection>
  );
}
