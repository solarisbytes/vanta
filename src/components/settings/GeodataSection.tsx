import { useRef, useState } from "react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Button, CONTROL_MIN_WIDTH_CLASS, Num } from "@/components/ui";
import { formatBytes, formatRelativeTime } from "@/lib/format";
import { showErrorToast } from "@/lib/toast";
import { isTauriRuntime } from "@/services/tauri";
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
  const geodataImporting = useAppStore((s) => s.geodataImporting);
  const refreshGeodata = useAppStore((s) => s.refreshGeodata);
  const importLocalGeodataFile = useAppStore((s) => s.importLocalGeodataFile);
  const pushToast = useAppStore((s) => s.pushToast);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const [picking, setPicking] = useState(false);
  const pickingRef = useRef(false);

  const handleImportLocal = async () => {
    if (!isTauriRuntime() || pickingRef.current || geodataImporting || geodataUpdating) return;
    pickingRef.current = true;
    setPicking(true);
    let selected: string | string[] | null = null;
    try {
      selected = await openDialog({
        multiple: false,
        filters: [
          {
            name: t("settings.geodata.importLocal.filterName"),
            extensions: ["metadb", "dat", "mmdb"],
          },
        ],
      });
    } catch (err) {
      showErrorToast(pushToast, t("settings.geodata.actions.importFailed"), err);
      return;
    } finally {
      pickingRef.current = false;
      setPicking(false);
    }
    if (!selected || typeof selected !== "string") return;
    await importLocalGeodataFile(selected);
  };

  const geodataBusy = picking || geodataImporting || geodataUpdating;

  return (
    <SettingsSection label={t("settings.geodata.section")}>
      {(geodataStatus?.files ?? []).map((file) => (
        <SettingsRow key={file.name} title={t("settings.geodata.fileTitle", { label: file.label })}>
          <div className="shrink-0 text-right">
            <Num as="div" className="text-xs text-fg">
              {fileSizeLabel(file, t)}
            </Num>
            <div className="text-caption text-fg-muted">{fileMetaLabel(file, t)}</div>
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
          disabled={geodataBusy}
          onClick={() => void refreshGeodata()}
        >
          {geodataUpdating
            ? t("settings.geodata.actions.updating")
            : t("settings.geodata.actions.update")}
        </Button>
      </SettingsRow>

      {isTauriRuntime() && (
        <SettingsRow
          title={t("settings.geodata.importLocal.title")}
          description={t("settings.geodata.importLocal.description")}
        >
          <Button
            variant="secondary"
            className={CONTROL_MIN_WIDTH_CLASS}
            disabled={geodataBusy}
            onClick={() => void handleImportLocal()}
          >
            {geodataImporting
              ? t("settings.geodata.actions.importing")
              : t("settings.geodata.actions.chooseFile")}
          </Button>
        </SettingsRow>
      )}
    </SettingsSection>
  );
}
