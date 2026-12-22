import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button, FormField, Input, RightDrawer } from "@/components/ui";
import { useAppStore } from "@/stores/useAppStore";

function isValidPort(value: number): boolean {
  return Number.isInteger(value) && value > 0 && value < 65536;
}

export function PortDrawer({
  open,
  currentPort,
  currentControllerPort,
  onClose,
}: {
  open: boolean;
  currentPort: number;
  currentControllerPort: number;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const updateSettings = useAppStore((s) => s.updateSettings);
  const pushToast = useAppStore((s) => s.pushToast);
  const [draft, setDraft] = useState(String(currentPort));
  const [controllerDraft, setControllerDraft] = useState(String(currentControllerPort));

  useEffect(() => {
    if (open) {
      setDraft(String(currentPort));
      setControllerDraft(String(currentControllerPort));
    }
  }, [open, currentPort, currentControllerPort]);

  const parsed = Number(draft.trim());
  const parsedController = Number(controllerDraft.trim());
  const valid = isValidPort(parsed);
  const controllerValid = isValidPort(parsedController);
  const portsCollide = valid && controllerValid && parsed === parsedController;
  const canSave = valid && controllerValid && !portsCollide;

  let controllerError: string | undefined;
  if (controllerDraft.trim() && !controllerValid) {
    controllerError = t("settings.dialogs.port.invalidDescription");
  } else if (portsCollide) {
    controllerError = t("settings.dialogs.port.portsEqual");
  }

  const handleSave = async () => {
    if (!canSave) {
      pushToast({
        title: t("settings.dialogs.port.invalidTitle"),
        description: t("settings.dialogs.port.invalidDescription"),
        variant: "error",
      });
      return;
    }
    const patch: { mixedPort?: number; controllerPort?: number } = {};
    if (parsed !== currentPort) patch.mixedPort = parsed;
    if (parsedController !== currentControllerPort) patch.controllerPort = parsedController;
    if (Object.keys(patch).length > 0) await updateSettings(patch);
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
          <Button variant="primary" disabled={!canSave} onClick={() => void handleSave()}>
            {t("settings.common.save")}
          </Button>
        </>
      }
    >
      <FormField
        label={t("settings.dialogs.port.label")}
        hint={t("settings.dialogs.port.hint")}
        error={draft.trim() && !valid ? t("settings.dialogs.port.invalidDescription") : undefined}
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
      <FormField
        label={t("settings.dialogs.port.controllerLabel")}
        hint={t("settings.dialogs.port.controllerHint")}
        error={controllerError}
      >
        <Input
          aria-label={t("settings.dialogs.port.controllerAriaLabel")}
          inputMode="numeric"
          value={controllerDraft}
          onChange={(e) => setControllerDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") void handleSave();
          }}
          mono
          className={controllerValid ? undefined : "border-danger/70 focus:border-danger"}
        />
      </FormField>
    </RightDrawer>
  );
}
