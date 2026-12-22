import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Badge, Button, ConfirmDialog, InlineAlert, Switch, TextButton } from "@/components/ui";
import { formatRelativeTime } from "@/lib/format";
import { getBackupBadge } from "./backupViewModel";
import { EncryptionPassphraseDialog } from "./EncryptionPassphraseDialog";
import type { BackupConfigController } from "./useBackupConfig";

export function BackupTab({ config }: { config: BackupConfigController }) {
  const { t } = useTranslation();
  const backupBadge = getBackupBadge(config.config, t, config.hydrated);
  const [passphraseDialog, setPassphraseDialog] = useState<"setup" | "rotate" | null>(null);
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
            disabled={settingsBusy}
            onCheckedChange={(checked) => {
              if (checked) {
                if (!hasPassphrase) {
                  setPassphraseDialog("setup");
                  return;
                }
                void config.persistGlobal({ encryptionEnabled: true });
                return;
              }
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

        {hasPassphrase && (
          <div className="flex flex-wrap items-center gap-2">
            <Button
              size="sm"
              variant="secondary"
              disabled={settingsBusy}
              onClick={() => setPassphraseDialog("rotate")}
            >
              {t("settings.backup.encryption.modifyPassphrase")}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              disabled={settingsBusy}
              onClick={() => setEncryptionConfirm("clear")}
            >
              {t("settings.backup.encryption.clearPassphrase")}
            </Button>
          </div>
        )}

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

      <EncryptionPassphraseDialog
        open={passphraseDialog !== null}
        mode={passphraseDialog ?? "setup"}
        onCancel={() => setPassphraseDialog(null)}
        onSubmit={async (passphrase) => {
          const ok = await config.persistGlobal(
            passphraseDialog === "setup"
              ? { encryptionPassphrase: passphrase, encryptionEnabled: true }
              : { encryptionPassphrase: passphrase }
          );
          if (ok) setPassphraseDialog(null);
          return ok;
        }}
      />

      <ConfirmDialog
        open={encryptionConfirm !== null}
        title={
          encryptionConfirm === "clear"
            ? t("settings.backup.encryption.clearPassphrase")
            : t("settings.backup.encryption.title")
        }
        description={
          encryptionConfirm === "clear"
            ? t("settings.backup.encryption.lostWarning")
            : t("settings.backup.encryption.disableDescription")
        }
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
