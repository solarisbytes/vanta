import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button, ConfirmDialog, FormField, Input, Num, RightDrawer, Select } from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { cn } from "@/lib/cn";
import { useAppStore } from "@/stores/useAppStore";
import type { CoreLogLevel } from "@/types/vanta";
import { SettingsSection } from "./SettingsSection";
import { SettingsRow, SettingsRowChevron } from "./SettingsRow";

const CORE_LOG_LEVELS: CoreLogLevel[] = ["error", "warning", "info", "debug"];

export function LoggingSection() {
  const { t } = useTranslation();
  const logRetentionDays = useAppStore((s) => s.logRetentionDays);
  const coreLogLevel = useAppStore((s) => s.coreLogLevel);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const clearLogs = useAppStore((s) => s.clearLogs);
  const pushToast = useAppStore((s) => s.pushToast);
  const [open, setOpen] = useState(false);
  const [confirmClearOpen, setConfirmClearOpen] = useState(false);
  const { pending: clearing, run: runClear } = useAsyncAction();

  const handleClear = () =>
    runClear(async () => {
      const cleared = await clearLogs();
      if (cleared) {
        setConfirmClearOpen(false);
        pushToast({ title: t("settings.logging.cleared"), variant: "success" });
      }
    });

  return (
    <>
      <SettingsSection label={t("settings.logging.section")}>
        <SettingsRow title={t("settings.logging.level.title")}>
          <Select
            className="w-auto shrink-0"
            aria-label={t("settings.logging.level.ariaLabel")}
            value={coreLogLevel}
            onChange={(e) => void updateSettings({ coreLogLevel: e.target.value as CoreLogLevel })}
          >
            {CORE_LOG_LEVELS.map((level) => (
              <option key={level} value={level}>
                {t(`settings.logging.level.options.${level}`)}
              </option>
            ))}
          </Select>
        </SettingsRow>

        <SettingsRow title={t("settings.logging.rotation.title")} onClick={() => setOpen(true)}>
          <div className="flex shrink-0 items-center gap-1.5 text-right text-xs text-fg-muted">
            <Num>{t("settings.logging.rotation.retention", { count: logRetentionDays })}</Num>
            <SettingsRowChevron />
          </div>
        </SettingsRow>

        <SettingsRow title={t("settings.logging.clearAll.title")}>
          <Button
            variant="danger"
            aria-label={t("settings.logging.clearAll.title")}
            onClick={() => setConfirmClearOpen(true)}
          >
            {t("settings.common.clear")}
          </Button>
        </SettingsRow>
      </SettingsSection>

      <LogRotationDrawer open={open} onClose={() => setOpen(false)} />

      <ConfirmDialog
        open={confirmClearOpen}
        title={t("settings.logging.clearAll.confirmTitle")}
        description={t("settings.logging.clearAll.confirmDescription")}
        confirmText={t("settings.logging.clearAll.confirm")}
        cancelText={t("settings.common.cancel")}
        loading={clearing}
        onCancel={() => {
          if (!clearing) setConfirmClearOpen(false);
        }}
        onConfirm={handleClear}
      />
    </>
  );
}

function LogRotationDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const logRetentionDays = useAppStore((s) => s.logRetentionDays);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const [days, setDays] = useState(String(logRetentionDays));
  const { pending: saving, run } = useAsyncAction();

  useEffect(() => {
    if (open) setDays(String(logRetentionDays));
  }, [open, logRetentionDays]);

  const daysValue = Number(days.trim());
  const valid = Number.isInteger(daysValue) && daysValue >= 1 && daysValue <= 365;

  const handleSave = () => {
    if (!valid) return;
    void run(async () => {
      await updateSettings({ logRetentionDays: daysValue });
      onClose();
    });
  };

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      closeDisabled={saving}
      title={t("settings.logging.dialog.title")}
      closeLabel={t("settings.common.close")}
      className="max-w-md"
      footer={
        <>
          <Button variant="secondary" disabled={saving} onClick={onClose}>
            {t("settings.common.cancel")}
          </Button>
          <Button variant="primary" disabled={!valid || saving} onClick={handleSave}>
            {t("settings.common.save")}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <p className="text-xs leading-relaxed text-fg-muted">
          {t("settings.logging.dialog.description")}
        </p>
        <FormField
          label={t("settings.logging.dialog.retentionDays")}
          error={!valid ? t("settings.logging.dialog.retentionError") : undefined}
        >
          <Input
            autoFocus
            aria-label={t("settings.logging.dialog.retentionDaysAriaLabel")}
            inputMode="numeric"
            value={days}
            disabled={saving}
            onChange={(e) => setDays(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && valid) handleSave();
            }}
            mono
            className={cn(!valid && "border-danger/70")}
          />
        </FormField>
      </div>
    </RightDrawer>
  );
}
