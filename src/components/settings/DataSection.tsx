import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button, ConfirmDialog } from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { showErrorToast } from "@/lib/toast";
import { clearTrafficStats } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import { SettingsSection } from "./SettingsSection";
import { SettingsRow } from "./SettingsRow";

export function DataSection() {
  const { t } = useTranslation();
  const pushToast = useAppStore((s) => s.pushToast);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const { pending: clearing, run } = useAsyncAction();

  const handleClear = () =>
    run(async () => {
      try {
        await clearTrafficStats();
        setConfirmOpen(false);
        pushToast({ title: t("settings.data.clearStats.cleared"), variant: "success" });
      } catch (err) {
        showErrorToast(pushToast, t("settings.data.clearStats.failed"), err);
      }
    });

  return (
    <>
      <SettingsSection label={t("settings.data.section")} id="settings-traffic-data">
        <SettingsRow title={t("settings.data.clearStats.title")}>
          <Button
            variant="danger"
            aria-label={t("settings.data.clearStats.title")}
            onClick={() => setConfirmOpen(true)}
          >
            {t("settings.common.clear")}
          </Button>
        </SettingsRow>
      </SettingsSection>

      <ConfirmDialog
        open={confirmOpen}
        title={t("settings.data.clearStats.confirmTitle")}
        description={t("settings.data.clearStats.confirmDescription")}
        confirmText={t("settings.data.clearStats.confirm")}
        cancelText={t("settings.common.cancel")}
        loading={clearing}
        onCancel={() => {
          if (!clearing) setConfirmOpen(false);
        }}
        onConfirm={handleClear}
      />
    </>
  );
}
