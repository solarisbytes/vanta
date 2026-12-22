import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Button,
  Checkbox,
  FormField,
  InlineAlert,
  Input,
  Modal,
  ModalFooter,
  ModalHeader,
} from "@/components/ui";

export type EncryptionPassphraseDialogMode = "setup" | "rotate";

export function EncryptionPassphraseDialog({
  open,
  mode,
  onCancel,
  onSubmit,
}: {
  open: boolean;
  mode: EncryptionPassphraseDialogMode;
  onCancel: () => void;
  onSubmit: (passphrase: string) => Promise<boolean>;
}) {
  const { t } = useTranslation();
  const [passphrase, setPassphrase] = useState("");
  const [confirmPassphrase, setConfirmPassphrase] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [acknowledged, setAcknowledged] = useState(false);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!open) return;
    setPassphrase("");
    setConfirmPassphrase("");
    setError(null);
    setAcknowledged(false);
    setSubmitting(false);
  }, [open, mode]);

  const title =
    mode === "setup"
      ? t("settings.backup.encryption.setupTitle")
      : t("settings.backup.encryption.rotateTitle");
  const description =
    mode === "setup"
      ? t("settings.backup.encryption.setupDescription")
      : t("settings.backup.encryption.rotateDescription");

  const handleSubmit = async () => {
    if (submitting) return;
    setError(null);
    if (passphrase.length < 8) {
      setError(t("settings.backup.encryption.minLength"));
      return;
    }
    if (passphrase !== confirmPassphrase) {
      setError(t("settings.backup.encryption.mismatch"));
      return;
    }
    if (mode === "rotate" && !acknowledged) return;
    setSubmitting(true);
    try {
      await onSubmit(passphrase);
    } finally {
      setSubmitting(false);
    }
  };

  const submitDisabled =
    submitting ||
    passphrase.length === 0 ||
    confirmPassphrase.length === 0 ||
    (mode === "rotate" && !acknowledged);

  return (
    <Modal
      open={open}
      onClose={() => {
        if (!submitting) onCancel();
      }}
      ariaLabel={title}
      className="w-full max-w-md overflow-hidden"
    >
      <ModalHeader title={title} onClose={onCancel} closeDisabled={submitting} />
      <div className="space-y-3 p-5">
        <p className="text-body leading-relaxed text-fg-secondary">{description}</p>
        <InlineAlert variant="warning">{t("settings.backup.encryption.lostWarning")}</InlineAlert>
        <div className="space-y-3">
          <FormField label={t("settings.backup.encryption.passphraseLabel")}>
            <Input
              type="password"
              value={passphrase}
              onChange={(event) => {
                setPassphrase(event.target.value);
                setError(null);
              }}
              placeholder={t("settings.backup.encryption.passphrasePlaceholder")}
              disabled={submitting}
            />
          </FormField>
          <FormField label={t("settings.backup.encryption.confirmLabel")}>
            <Input
              type="password"
              value={confirmPassphrase}
              onChange={(event) => {
                setConfirmPassphrase(event.target.value);
                setError(null);
              }}
              placeholder={t("settings.backup.encryption.confirmPlaceholder")}
              disabled={submitting}
            />
          </FormField>
        </div>
        {error && (
          <p role="alert" className="text-caption text-danger">
            {error}
          </p>
        )}
        {mode === "rotate" && (
          <Checkbox checked={acknowledged} onCheckedChange={setAcknowledged} disabled={submitting}>
            {t("settings.backup.encryption.rotateAcknowledge")}
          </Checkbox>
        )}
      </div>
      <ModalFooter>
        <Button variant="secondary" disabled={submitting} onClick={onCancel}>
          {t("ui.cancel")}
        </Button>
        <Button variant="primary" disabled={submitDisabled} onClick={() => void handleSubmit()}>
          {submitting
            ? t("ui.processing")
            : mode === "setup"
              ? t("settings.backup.encryption.saveAndEnable")
              : t("settings.backup.encryption.updatePassphrase")}
        </Button>
      </ModalFooter>
    </Modal>
  );
}
