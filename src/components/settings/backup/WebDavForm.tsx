import { useTranslation } from "react-i18next";
import { FormField, Input } from "@/components/ui";
import type { BackupBackendConfig } from "@/types/vanta";

type WebDavBackend = Extract<BackupBackendConfig, { kind: "webdav" }>;

export function WebDavForm({
  backend,
  onChange,
  secret,
  onSecretChange,
  savedSecretMatchesBackend,
}: {
  backend: WebDavBackend;
  onChange: (next: WebDavBackend) => void;
  secret: string;
  onSecretChange: (value: string) => void;
  savedSecretMatchesBackend: boolean;
}) {
  const { t } = useTranslation();

  return (
    <div className="space-y-3">
      <FormField
        label={t("settings.backup.connection.serverLabel")}
        hint={t("settings.backup.connection.serverHint")}
      >
        <Input
          aria-label={t("settings.backup.connection.serverAriaLabel")}
          placeholder="https://dav.example.com/dav/"
          spellCheck={false}
          autoComplete="off"
          value={backend.serverUrl}
          onChange={(event) => onChange({ ...backend, serverUrl: event.target.value })}
        />
      </FormField>
      <div className="grid grid-cols-2 gap-3">
        <FormField label={t("settings.backup.connection.remoteDirLabel")}>
          <Input
            aria-label={t("settings.backup.connection.remoteDirAriaLabel")}
            placeholder="vanta-mihomo-backup"
            spellCheck={false}
            autoComplete="off"
            value={backend.remotePath}
            onChange={(event) => onChange({ ...backend, remotePath: event.target.value })}
          />
        </FormField>
        <FormField label={t("settings.backup.connection.usernameLabel")}>
          <Input
            aria-label={t("settings.backup.connection.usernameAriaLabel")}
            autoComplete="off"
            spellCheck={false}
            value={backend.username}
            onChange={(event) => onChange({ ...backend, username: event.target.value })}
          />
        </FormField>
      </div>
      <FormField
        label={t("settings.backup.connection.passwordLabel")}
        hint={t("settings.backup.connection.passwordHint")}
      >
        <Input
          aria-label={t("settings.backup.connection.passwordAriaLabel")}
          type="password"
          autoComplete="new-password"
          placeholder={
            savedSecretMatchesBackend
              ? t("settings.backup.connection.passwordSavedPlaceholder")
              : t("settings.backup.connection.passwordPlaceholder")
          }
          value={secret}
          onChange={(event) => onSecretChange(event.target.value)}
        />
      </FormField>
    </div>
  );
}
