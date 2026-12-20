import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button, FormField, Input, RightDrawer } from "@/components/ui";
import { useAppStore } from "@/stores/useAppStore";

export function PortDrawer({
  open,
  currentPort,
  onClose,
}: {
  open: boolean;
  currentPort: number;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const updateSettings = useAppStore((s) => s.updateSettings);
  const pushToast = useAppStore((s) => s.pushToast);
  const [draft, setDraft] = useState(String(currentPort));

  useEffect(() => {
    if (open) setDraft(String(currentPort));
  }, [open, currentPort]);

  const parsed = Number(draft.trim());
  const valid = Number.isInteger(parsed) && parsed > 0 && parsed < 65536;

  const handleSave = async () => {
    if (!valid) {
      pushToast({
        title: t("settings.dialogs.port.invalidTitle"),
        description: t("settings.dialogs.port.invalidDescription"),
        variant: "error",
      });
      return;
    }
    if (parsed !== currentPort) {
      await updateSettings({ mixedPort: parsed });
    }
    onClose();
  };

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("settings.dialogs.port.title")}
      className="max-w-md"
      footer={
        <>
          <Button variant="secondary" onClick={onClose}>
            {t("settings.common.cancel")}
          </Button>
          <Button variant="primary" disabled={!valid} onClick={() => void handleSave()}>
            {t("settings.common.save")}
          </Button>
        </>
      }
    >
      <FormField
        label={t("settings.dialogs.port.label")}
        hint={t("settings.dialogs.port.hint")}
        error={!valid && draft.trim() ? t("settings.dialogs.port.invalidDescription") : undefined}
      >
        <Input
          autoFocus
          aria-label={t("settings.dialogs.port.ariaLabel")}
          inputMode="numeric"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") void handleSave();
          }}
          mono
          className={valid ? undefined : "border-danger/70 focus:border-danger"}
        />
      </FormField>
    </RightDrawer>
  );
}
