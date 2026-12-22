import { useEffect, useState } from "react";
import { Loader2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button, FormField, Icon, InlineAlert, Input, TextButton } from "@/components/ui";
import { signInGoogleDrive } from "@/services/tauri";
import type { BackupBackendConfig } from "@/types/vanta";
import { GDRIVE_CREDENTIAL_TOKEN_PREFIX } from "./backupViewModel";

type GDriveBackend = Extract<BackupBackendConfig, { kind: "gdrive" }>;

export function GDriveForm({
  backend,
  onChange,
  secret,
  onSecretChange,
  onDisconnect,
  savedSecretMatchesBackend,
  builtinClientAvailable = true,
  busy = false,
}: {
  backend: GDriveBackend;
  onChange: (next: GDriveBackend) => void;
  secret: string;
  onSecretChange: (value: string) => void;
  onDisconnect: (next: GDriveBackend) => void;
  savedSecretMatchesBackend: boolean;
  builtinClientAvailable?: boolean;
  busy?: boolean;
}) {
  const { t } = useTranslation();
  const [signingIn, setSigningIn] = useState(false);
  const [authError, setAuthError] = useState<string | null>(null);
  const [clientSecret, setClientSecret] = useState("");
  const [showAdvanced, setShowAdvanced] = useState(!builtinClientAvailable);

  // The config may load after this form mounts (BackupChannelForm defaults the
  // flag to true while loading), so reveal the fields once we learn there is no
  // built-in client.
  useEffect(() => {
    if (!builtinClientAvailable) setShowAdvanced(true);
  }, [builtinClientAvailable]);

  let clientId = backend.clientId ?? "";
  const authorized = savedSecretMatchesBackend || secret.trim().length > 0;
  const connected = Boolean(backend.accountEmail.trim()) && authorized;
  const showBuiltinUnavailable = !builtinClientAvailable && !clientId.trim() && !connected;

  let clientIdHint = t("settings.backup.connection.gdrive.clientIdHintNoBuiltin");
  if (builtinClientAvailable) {
    clientIdHint = t("settings.backup.connection.gdrive.clientIdHint");
  }

  const handleSignIn = async () => {
    if (signingIn || busy) return;
    const trimmedClientId = clientId.trim();
    const trimmedClientSecret = clientSecret.trim();
    if (!builtinClientAvailable && !trimmedClientId) {
      setShowAdvanced(true);
      setAuthError(t("settings.backup.connection.gdrive.clientIdMissingNoBuiltin"));
      return;
    }
    if (trimmedClientId && !trimmedClientSecret) {
      setAuthError(t("settings.backup.connection.gdrive.clientSecretRequired"));
      return;
    }
    setSigningIn(true);
    setAuthError(null);
    try {
      const result = await signInGoogleDrive(
        trimmedClientId || undefined,
        trimmedClientSecret || undefined
      );
      if (!result) return;
      // The refresh token and client secret stay in Rust memory; only an
      // opaque, short-lived handle is kept in the form's secret state.
      onSecretChange(`${GDRIVE_CREDENTIAL_TOKEN_PREFIX}${result.credentialToken}`);
      onChange({
        ...backend,
        clientId: trimmedClientId,
        accountEmail: result.accountEmail,
      });
      setClientSecret("");
    } catch (err) {
      setAuthError(err instanceof Error ? err.message : String(err));
    } finally {
      setSigningIn(false);
    }
  };

  let actionLabel = t("settings.backup.connection.gdrive.signIn");
  if (connected) actionLabel = t("settings.backup.connection.gdrive.disconnect");
  if (signingIn) actionLabel = t("settings.backup.connection.gdrive.signingIn");

  const handleDisconnect = () => {
    if (signingIn || busy) return;
    setAuthError(null);
    setClientSecret("");
    onDisconnect({ ...backend, accountEmail: "" });
  };

  return (
    <div className="space-y-3">
      <div className="flex items-center justify-between gap-3">
        <p className="min-w-0 truncate text-body text-fg">
          {connected
            ? t("settings.backup.connection.gdrive.connectedAs", { email: backend.accountEmail })
            : t("settings.backup.connection.gdrive.notConnected")}
        </p>
        <Button
          variant="secondary"
          size="sm"
          className="shrink-0"
          disabled={signingIn || busy}
          onClick={connected ? handleDisconnect : () => void handleSignIn()}
        >
          {signingIn && <Icon icon={Loader2} className="animate-spin" />}
          {actionLabel}
        </Button>
      </div>

      {!connected && (
        <p className="text-caption leading-relaxed text-fg-muted">
          {t("settings.backup.connection.gdrive.signInHint")}
        </p>
      )}

      {showBuiltinUnavailable && (
        <InlineAlert variant="info">
          {t("settings.backup.connection.gdrive.builtinUnavailable")}
        </InlineAlert>
      )}

      {authError && <InlineAlert variant="error">{authError}</InlineAlert>}

      <FormField
        label={t("settings.backup.connection.gdrive.folderIdLabel")}
        hint={t("settings.backup.connection.gdrive.folderIdHint")}
      >
        <Input
          aria-label={t("settings.backup.connection.gdrive.folderIdAriaLabel")}
          placeholder={t("settings.backup.connection.gdrive.folderIdPlaceholder")}
          spellCheck={false}
          autoComplete="off"
          value={backend.folderId}
          onChange={(event) => onChange({ ...backend, folderId: event.target.value })}
        />
      </FormField>

      <TextButton
        tone="muted"
        className="text-caption"
        aria-expanded={showAdvanced}
        onClick={() => setShowAdvanced((value) => !value)}
      >
        {t("settings.backup.connection.gdrive.advanced")}
      </TextButton>

      {showAdvanced && (
        <div className="space-y-3">
          <FormField
            label={t("settings.backup.connection.gdrive.clientIdLabel")}
            hint={clientIdHint}
          >
            <Input
              aria-label={t("settings.backup.connection.gdrive.clientIdAriaLabel")}
              placeholder="1234567890-abcdef.apps.googleusercontent.com"
              spellCheck={false}
              autoComplete="off"
              value={clientId}
              onChange={(event) => onChange({ ...backend, clientId: event.target.value })}
            />
          </FormField>
          <FormField
            label={t("settings.backup.connection.gdrive.clientSecretLabel")}
            hint={t("settings.backup.connection.gdrive.clientSecretHint")}
          >
            <Input
              aria-label={t("settings.backup.connection.gdrive.clientSecretAriaLabel")}
              type="password"
              autoComplete="new-password"
              placeholder={t("settings.backup.connection.gdrive.clientSecretPlaceholder")}
              value={clientSecret}
              onChange={(event) => setClientSecret(event.target.value)}
            />
          </FormField>
        </div>
      )}
    </div>
  );
}
