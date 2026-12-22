import { forwardRef, useCallback, useEffect, useImperativeHandle, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { FormField, Input } from "@/components/ui";
import type { BackupBackendConfig, BackupChannel } from "@/types/vanta";
import {
  backendLabel,
  backendRequiresSecret,
  createChannelId,
  defaultBackendConfig,
  isBackendConfigured,
} from "./backupViewModel";
import type { BackupConfigController } from "./useBackupConfig";
import { FolderForm } from "./FolderForm";
import { GDriveForm } from "./GDriveForm";
import { S3Form } from "./S3Form";
import { WebDavForm } from "./WebDavForm";

export interface ChannelFormHandle {
  submit: () => void;
  test: () => void;
}

export interface ChannelFormState {
  dirty: boolean;
  canSave: boolean;
  saving: boolean;
}

function backendEquals(left: BackupBackendConfig, right: BackupBackendConfig): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

export const BackupChannelForm = forwardRef<
  ChannelFormHandle,
  {
    config: BackupConfigController;
    kind: BackupBackendConfig["kind"];
    channel?: BackupChannel;
    onStateChange: (state: ChannelFormState) => void;
    onSaved: (channel: BackupChannel) => void;
  }
>(function BackupChannelForm({ config, kind, channel, onStateChange, onSaved }, ref) {
  const { t } = useTranslation();
  const initialName = channel?.name ?? "";
  const initialBackend = channel?.backend ?? defaultBackendConfig(kind);
  const [name, setName] = useState(initialName);
  const [backend, setBackend] = useState<BackupBackendConfig>(initialBackend);
  const [secret, setSecret] = useState("");
  const [clearSecret, setClearSecret] = useState(false);
  const initialRef = useRef({ name: initialName, backend: initialBackend });
  const idRef = useRef(channel?.id ?? createChannelId());

  const dirty =
    secret.length > 0 ||
    clearSecret ||
    name !== initialRef.current.name ||
    !backendEquals(backend, initialRef.current.backend);
  const requiresSecret = backendRequiresSecret(backend);
  const hasSavedSecret = Boolean(channel?.hasSecret && channel.backend.kind === backend.kind);
  const complete =
    isBackendConfigured(backend) && (!requiresSecret || hasSavedSecret || secret.trim().length > 0);
  const saving = config.busyAction === "save";
  const canSave =
    (complete || clearSecret) && config.busyAction === null && (channel ? dirty : true);

  const buildInput = useCallback(
    () => ({
      id: idRef.current,
      name,
      backend,
      secret,
      clearSecret,
      isNew: !channel,
    }),
    [backend, channel, clearSecret, name, secret]
  );

  const handleSubmit = useCallback(async () => {
    if (!canSave) return;
    const saved = await config.saveChannel(buildInput());
    if (saved) {
      setClearSecret(false);
      // The backend consumes the opaque GDrive credential handle once it has
      // been persisted; never keep a stale handle in React state.
      setSecret("");
      onSaved(saved);
    }
  }, [buildInput, canSave, config, onSaved]);

  const handleGDriveDisconnect = useCallback(
    async (next: BackupBackendConfig) => {
      if (config.busyAction !== null) return;
      setBackend(next);
      setSecret("");
      if (!channel) return;
      const clearedBackend =
        channel.backend.kind === "gdrive" ? { ...channel.backend, accountEmail: "" } : next;
      setClearSecret(true);
      const saved = await config.saveChannel({
        id: idRef.current,
        name: channel.name,
        backend: clearedBackend,
        secret: "",
        clearSecret: true,
        isNew: false,
      });
      if (saved) {
        setClearSecret(false);
        initialRef.current = { name: channel.name, backend: clearedBackend };
      }
    },
    [channel, config]
  );

  useImperativeHandle(
    ref,
    () => ({
      submit: () => void handleSubmit(),
      test: () => {
        if (config.busyAction !== null) return;
        void config.testChannel(buildInput());
      },
    }),
    [buildInput, config, handleSubmit]
  );

  useEffect(() => {
    onStateChange({ dirty, canSave, saving });
  }, [canSave, dirty, onStateChange, saving]);

  const savedSecretMatchesBackend = Boolean(
    channel?.hasSecret && channel.backend.kind === backend.kind && isBackendConfigured(backend)
  );

  return (
    <div className="space-y-4">
      <FormField label={t("settings.backup.channels.nameLabel")}>
        <Input
          maxLength={100}
          aria-label={t("settings.backup.channels.nameAriaLabel")}
          placeholder={backendLabel(kind, t)}
          spellCheck={false}
          autoComplete="off"
          value={name}
          onChange={(event) => setName(event.target.value)}
        />
      </FormField>

      {backend.kind === "webdav" && (
        <WebDavForm
          backend={backend}
          onChange={setBackend}
          secret={secret}
          onSecretChange={setSecret}
          savedSecretMatchesBackend={savedSecretMatchesBackend}
        />
      )}
      {backend.kind === "folder" && (
        <FolderForm
          backend={backend}
          onChange={setBackend}
          platformHints={
            config.config?.platformHints ?? {
              icloudDriveAvailable: false,
              icloudDrivePath: null,
            }
          }
        />
      )}
      {backend.kind === "s3" && (
        <S3Form
          backend={backend}
          onChange={setBackend}
          secret={secret}
          onSecretChange={setSecret}
          savedSecretMatchesBackend={savedSecretMatchesBackend}
        />
      )}

      {backend.kind === "gdrive" && (
        <GDriveForm
          backend={backend}
          onChange={setBackend}
          secret={secret}
          onSecretChange={(value) => {
            setSecret(value);
            if (value.trim()) setClearSecret(false);
          }}
          onDisconnect={handleGDriveDisconnect}
          savedSecretMatchesBackend={savedSecretMatchesBackend}
          builtinClientAvailable={config.config?.gdriveBuiltinClient ?? true}
          busy={config.busyAction !== null}
        />
      )}
    </div>
  );
});
