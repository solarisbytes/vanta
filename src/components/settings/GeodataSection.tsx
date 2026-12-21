import { useState } from "react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Button, CONTROL_MIN_WIDTH_CLASS, Num } from "@/components/ui";
import { formatBytes, formatRelativeTime } from "@/lib/format";
import { showErrorToast } from "@/lib/toast";
import { importLocalGeodata, isTauriRuntime } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { GeodataFileStatus } from "@/types/vanta";
import { SettingsSection } from "./SettingsSection";
import { SettingsRow, SettingsSwitchRow } from "./SettingsRow";
import { INTERVAL_OPTIONS_STANDARD, IntervalSelect } from "./IntervalSelect";

function fileSizeLabel(file: GeodataFileStatus, t: TFunction): string {
  if (file.present) return formatBytes(file.sizeBytes);
  if (file.optional) return t("settings.geodata.optional");
  return t("settings.geodata.missing");
}

function fileMetaLabel(file: GeodataFileStatus, t: TFunction): string {
  if (file.present && file.updatedAt > 0) {
    return t("settings.geodata.updatedAt", {
      time: formatRelativeTime(file.updatedAt),
    });
  }
  if (file.optional) return t("settings.geodata.optionalHint");
  return t("settings.geodata.notDownloaded");
}

export function GeodataSection() {
  const { t } = useTranslation();
  const geodataAutoUpdate = useAppStore((s) => s.geodataAutoUpdate);
  const geodataUpdateIntervalHours = useAppStore((s) => s.geodataUpdateIntervalHours);
  const geodataStatus = useAppStore((s) => s.geodataStatus);
  const geodataUpdating = useAppStore((s) => s.geodataUpdating);
  const refreshGeodata = useAppStore((s) => s.refreshGeodata);
  const applyGeodataStatus = useAppStore((s) => s.applyGeodataStatus);
  const pushToast = useAppStore((s) => s.pushToast);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const [importingFile, setImportingFile] = useState<string | null>(null);

  const handleImportLocal = async (file: GeodataFileStatus) => {
    if (!isTauriRuntime() || importingFile) return;
    const ext = file.name.includes(".") ? file.name.split(".").pop() : undefined;
    try {
      const selected = await openDialog({
        multiple: false,
        filters: ext ? [{ name: file.name, extensions: [ext] }] : undefined,
      });
      if (!selected || typeof selected !== "string") return;
      setImportingFile(file.name);
      const next = await importLocalGeodata(file.name, selected);
      if (next) applyGeodataStatus(next);
      pushToast({
        title: t("settings.geodata.actions.importSuccess", { name: file.name }),
        variant: "success",
      });
    } catch (err) {
      showErrorToast(pushToast, t("settings.geodata.actions.importFailed"), err);
    } finally {
      setImportingFile(null);
    }
  };

  return (
    <SettingsSection label={t("settings.geodata.section")}>
      {(geodataStatus?.files ?? []).map((file) => (
        <SettingsRow key={file.name} title={t("settings.geodata.fileTitle", { label: file.label })}>
          <div className="flex shrink-0 items-center gap-3">
            <div className="text-right">
              <Num as="div" className="text-xs text-fg">
                {fileSizeLabel(file, t)}
              </Num>
              <div className="text-caption text-fg-muted">{fileMetaLabel(file, t)}</div>
            </div>
            {isTauriRuntime() && (
              <Button
                size="sm"
                variant="secondary"
                disabled={importingFile !== null || geodataUpdating}
                onClick={() => void handleImportLocal(file)}
              >
                {importingFile === file.name
                  ? t("settings.geodata.actions.importing")
                  : t("settings.geodata.actions.importLocal")}
              </Button>
            )}
          </div>
        </SettingsRow>
      ))}

      <SettingsSwitchRow
        title={t("settings.geodata.autoUpdate.title")}
        checked={geodataAutoUpdate}
        onCheckedChange={(v) => void updateSettings({ geodataAutoUpdate: v })}
      />

      <SettingsRow title={t("settings.geodata.interval.title")}>
        <IntervalSelect
          ariaLabel={t("settings.geodata.interval.ariaLabel")}
          disabled={!geodataAutoUpdate}
          value={geodataUpdateIntervalHours}
          options={INTERVAL_OPTIONS_STANDARD}
          onChange={(value) => void updateSettings({ geodataUpdateIntervalHours: value })}
        />
      </SettingsRow>

      <SettingsRow title={t("settings.geodata.updateNow.title")}>
        <Button
          variant="secondary"
          className={CONTROL_MIN_WIDTH_CLASS}
          disabled={geodataUpdating}
          onClick={() => void refreshGeodata()}
        >
          {geodataUpdating
            ? t("settings.geodata.actions.updating")
            : t("settings.geodata.actions.update")}
        </Button>
      </SettingsRow>
    </SettingsSection>
  );
}
