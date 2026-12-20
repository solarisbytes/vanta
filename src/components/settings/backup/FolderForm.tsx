import { useTranslation } from "react-i18next";
import { Button, FormField, Input } from "@/components/ui";
import { showErrorToast } from "@/lib/toast";
import { isTauriRuntime } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { BackupBackendConfig, BackupPlatformHints } from "@/types/vanta";

type FolderBackend = Extract<BackupBackendConfig, { kind: "folder" }>;

export function FolderForm({
  backend,
  onChange,
  platformHints,
}: {
  backend: FolderBackend;
  onChange: (next: FolderBackend) => void;
  platformHints: BackupPlatformHints;
}) {
  const { t } = useTranslation();
  const pushToast = useAppStore((s) => s.pushToast);
  const icloudAvailable = platformHints.icloudDriveAvailable;
  const icloudPath = platformHints.icloudDrivePath ?? "";

  const handleChoose = async () => {
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const selected = await open({
        directory: true,
        multiple: false,
        title: t("settings.backup.connection.folder.pathLabel"),
      });
      if (typeof selected === "string" && selected) {
        onChange({ ...backend, path: selected });
      }
    } catch (err) {
      showErrorToast(pushToast, t("settings.backup.connection.folder.chooseFailed"), err);
    }
  };

  const useICloudDrive = () => {
    if (!icloudAvailable || !icloudPath) return;
    const base = icloudPath.replace(/\/+$/, "");
    onChange({ ...backend, path: `${base}/Vanta Backups` });
  };

  return (
    <div className="space-y-3">
      <FormField
        label={t("settings.backup.connection.folder.pathLabel")}
        hint={t("settings.backup.connection.folder.pathHint")}
      >
        <div className="flex items-center gap-2">
          <Input
            aria-label={t("settings.backup.connection.folder.pathAriaLabel")}
            placeholder={t("settings.backup.connection.folder.pathPlaceholder")}
            spellCheck={false}
            autoComplete="off"
            value={backend.path}
            onChange={(event) => onChange({ ...backend, path: event.target.value })}
            containerClassName="min-w-0 flex-1"
          />
          <Button
            variant="secondary"
            className="shrink-0"
            disabled={!isTauriRuntime()}
            onClick={() => void handleChoose()}
          >
            {t("settings.backup.connection.folder.choose")}
          </Button>
        </div>
      </FormField>
      <div className="space-y-1.5">
        <Button variant="secondary" disabled={!icloudAvailable} onClick={useICloudDrive}>
          {t("settings.backup.connection.folder.icloudPreset")}
        </Button>
        {!icloudAvailable && (
          <p className="text-caption leading-relaxed text-fg-muted">
            {t("settings.backup.connection.folder.icloudUnavailable")}
          </p>
        )}
      </div>
    </div>
  );
}
