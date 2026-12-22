import { useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  ConfirmDialog,
  FormField,
  InlineAlert,
  Input,
  Switch,
  TextButton,
} from "@/components/ui";
import { formatRelativeTime } from "@/lib/format";
import { getBackupBadge } from "./backupViewModel";
import type { BackupConfigController } from "./useBackupConfig";

export function BackupTab({ config }: { config: BackupConfigController }) {
  const { t } = useTranslation();
  const backupBadge = getBackupBadge(config.config, t, config.hydrated);
  const [passphrase, setPassphrase] = useState("");
  const [confirmPassphrase, setConfirmPassphrase] = useState("");
  const [passphraseError, setPassphraseError] = useState<string | null>(null);
  const [encryptionConfirm, setEncryptionConfirm] = useState<"disable" | "clear" | null>(null);
  const [encryptionSaving, setEncryptionSaving] = useState(false);

  const encryptionEnabled = config.config?.encryptionEnabled ?? false;
  const allowPlaintextRestore = config.config?.allowPlaintextRestore ?? false;
  const hasPassphrase = config.config?.hasEncryptionPassphrase ?? false;
  const hasPlaintextChannelSecret = Boolean(
    config.config?.channels.some((channel) => channel.secretInPlaintext)
  );
  const settingsBusy = config.busyAction === "settings";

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

  const handleSavePassphrase = async (enableEncryption: boolean) => {
    setPassphraseError(null);
    if (passphrase.length < 8) {
      setPassphraseError(t("settings.backup.encryption.minLength"));
      return;
    }
    if (passphrase !== confirmPassphrase) {
      setPassphraseError(t("settings.backup.encryption.mismatch"));
      return;
    }
    const ok = await config.persistGlobal({
      encryptionPassphrase: passphrase,
      encryptionEnabled: enableEncryption ? true : undefined,
    });
    if (ok) {
      setPassphrase("");
      setConfirmPassphrase("");
    }
  };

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

      <div className="space-y-3 border-t border-line pt-4">
        <div className="flex items-center justify-between gap-3">
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <span className="text-xs font-medium text-fg">
                {t("settings.backup.encryption.title")}
              </span>
              {hasPassphrase && (
                <Badge variant="success">{t("settings.backup.encryption.keychainSaved")}</Badge>
              )}
            </div>
            <p className="mt-0.5 text-caption leading-relaxed text-fg-muted">
              {t("settings.backup.encryption.description")}
            </p>
          </div>
          <Switch
            checked={encryptionEnabled}
            disabled={settingsBusy || (!encryptionEnabled && !hasPassphrase)}
            onCheckedChange={(checked) => {
              if (checked) {
                void config.persistGlobal({ encryptionEnabled: true });
                return;
              }
              // Turning E2EE off is destructive for future backups: confirm
              // before persisting instead of flipping the switch immediately.
              setEncryptionConfirm("disable");
            }}
            label={t("settings.backup.encryption.title")}
          />
        </div>

        {!encryptionEnabled && (
          <InlineAlert variant="warning" role="status">
            {t("settings.backup.encryption.plaintextWarning")}
          </InlineAlert>
        )}
        {hasPlaintextChannelSecret && (
          <InlineAlert variant="warning" role="status">
            {t("settings.backup.encryption.plaintextSecretWarning")}
          </InlineAlert>
        )}
        <InlineAlert variant="warning">{t("settings.backup.encryption.lostWarning")}</InlineAlert>

        <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
          <FormField label={t("settings.backup.encryption.passphraseLabel")}>
            <Input
              type="password"
              value={passphrase}
              onChange={(event) => {
                setPassphrase(event.target.value);
                setPassphraseError(null);
              }}
              placeholder={t("settings.backup.encryption.passphrasePlaceholder")}
              disabled={settingsBusy}
            />
          </FormField>
          <FormField label={t("settings.backup.encryption.confirmLabel")}>
            <Input
              type="password"
              value={confirmPassphrase}
              onChange={(event) => {
                setConfirmPassphrase(event.target.value);
                setPassphraseError(null);
              }}
              placeholder={t("settings.backup.encryption.confirmPlaceholder")}
              disabled={settingsBusy}
            />
          </FormField>
        </div>

        {passphraseError && (
          <p role="alert" className="text-caption text-danger">
            {passphraseError}
          </p>
        )}

        {hasPassphrase && (passphrase.length > 0 || confirmPassphrase.length > 0) && (
          <InlineAlert variant="warning" role="status">
            {t("settings.backup.encryption.lostWarning")}
          </InlineAlert>
        )}

        <div className="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            variant="secondary"
            disabled={settingsBusy || !passphrase}
            onClick={() => void handleSavePassphrase(!encryptionEnabled && !hasPassphrase)}
          >
            {hasPassphrase
              ? t("settings.backup.encryption.updatePassphrase")
              : t("settings.backup.encryption.saveAndEnable")}
          </Button>
          {hasPassphrase && (
            <Button
              size="sm"
              variant="ghost"
              disabled={settingsBusy}
              onClick={() => setEncryptionConfirm("clear")}
            >
              {t("settings.backup.encryption.clearPassphrase")}
            </Button>
          )}
        </div>

        {encryptionEnabled && (
          <div className="flex items-center justify-between gap-3 border-t border-line pt-3">
            <div className="min-w-0">
              <div className="text-xs text-fg">
                {t("settings.backup.encryption.allowPlaintextTitle")}
              </div>
              <p className="mt-0.5 text-caption text-fg-muted">
                {t("settings.backup.encryption.allowPlaintextHint")}
              </p>
            </div>
            <Switch
              checked={allowPlaintextRestore}
              disabled={settingsBusy}
              onCheckedChange={(checked) =>
                void config.persistGlobal({ allowPlaintextRestore: checked })
              }
              label={t("settings.backup.encryption.allowPlaintextTitle")}
            />
          </div>
        )}
      </div>

      <ConfirmDialog
        open={encryptionConfirm !== null}
        title={
          encryptionConfirm === "clear"
            ? t("settings.backup.encryption.clearPassphrase")
            : t("settings.backup.encryption.title")
        }
        description={t("settings.backup.encryption.lostWarning")}
        confirmText={
          encryptionConfirm === "clear"
            ? t("settings.backup.encryption.clearPassphrase")
            : undefined
        }
        loading={settingsBusy || encryptionSaving}
        onCancel={() => setEncryptionConfirm(null)}
        onConfirm={async () => {
          if (!encryptionConfirm || encryptionSaving) return;
          const patch =
            encryptionConfirm === "clear"
              ? { encryptionEnabled: false, clearEncryptionPassphrase: true }
              : { encryptionEnabled: false };
          setEncryptionSaving(true);
          try {
            await config.persistGlobal(patch);
            setEncryptionConfirm(null);
          } finally {
            setEncryptionSaving(false);
          }
        }}
      />
    </div>
  );
}
