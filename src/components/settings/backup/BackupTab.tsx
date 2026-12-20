import { useTranslation } from "react-i18next";
import { Badge, TextButton } from "@/components/ui";
import { formatRelativeTime } from "@/lib/format";
import { getBackupBadge } from "./backupViewModel";
import type { BackupConfigController } from "./useBackupConfig";

export function BackupTab({ config }: { config: BackupConfigController }) {
  const { t } = useTranslation();
  const backupBadge = getBackupBadge(config.config, t, config.hydrated);

  let statusDetail = t("settings.backup.backup.neverBackedUp");
  if (config.actionError) {
    statusDetail = config.actionError;
  } else if (config.config?.lastError) {
    statusDetail = config.config.lastError;
  } else if (config.config?.lastBackupAt) {
    statusDetail = t("settings.backup.backup.lastBackupAt", {
      time: formatRelativeTime(config.config.lastBackupAt),
    });
  }

  return (
    <div className="space-y-4">
      <div className="space-y-2">
        <div className="flex items-center justify-between gap-3">
          <div className="min-w-0">
            <div className="text-xs font-medium text-fg">
              {t("settings.backup.backup.statusTitle")}
            </div>
            <p
              className={
                config.actionError || config.config?.lastError
                  ? "mt-0.5 break-words text-caption leading-relaxed text-danger"
                  : "mt-0.5 text-caption leading-relaxed text-fg-secondary"
              }
            >
              {statusDetail}
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <Badge variant={backupBadge.variant}>{backupBadge.label}</Badge>
            <TextButton
              tone="accent"
              className="shrink-0 text-body"
              disabled={!config.anyChannelReady || config.busyAction === "backup"}
              onClick={() => void config.handleBackupNow()}
            >
              {config.busyAction === "backup"
                ? t("settings.backup.backup.backingUp")
                : t("settings.backup.backup.backupNow")}
            </TextButton>
          </div>
        </div>
      </div>
    </div>
  );
}
