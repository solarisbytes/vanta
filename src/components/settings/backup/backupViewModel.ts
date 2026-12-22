import type { TFunction } from "i18next";
import type { BackupBackendConfig, BackupChannel, BackupConfig } from "@/types/vanta";
import { formatDateTime as formatDateTimeValue } from "@/lib/format";

export type BackupTopTab = "backup" | "restore";
export type BusyAction = "save" | "test" | "delete" | "backup" | "settings";
export type BadgeVariant = "neutral" | "accent" | "success" | "warning" | "danger";

export type ConnectionView =
  | { mode: "list" }
  | { mode: "new"; kind: BackupBackendConfig["kind"] }
  | { mode: "edit"; channelId: string };

export const BACKUP_BACKENDS: BackupBackendConfig["kind"][] = ["webdav", "folder", "s3", "gdrive"];

/**
 * Prefix of the opaque credential marker stored in the channel secret state.
 * Must match `CREDENTIAL_TOKEN_PREFIX` in
 * `src-tauri/src/core/backup/gdrive_auth.rs`; the backend resolves it to the
 * real credential kept in Rust memory.
 */
export const GDRIVE_CREDENTIAL_TOKEN_PREFIX = "vanta-gdrive-token:";

export function defaultBackendConfig(kind: BackupBackendConfig["kind"]): BackupBackendConfig {
  switch (kind) {
    case "webdav":
      return {
        kind: "webdav",
        serverUrl: "",
        username: "",
        remotePath: "vanta-mihomo-backup",
      };
    case "folder":
      return { kind: "folder", path: "" };
    case "s3":
      return {
        kind: "s3",
        endpoint: "",
        region: "auto",
        bucket: "",
        prefix: "vanta-mihomo-backup",
        accessKeyId: "",
        addressingStyle: "auto",
      };
    case "gdrive":
      return { kind: "gdrive", folderId: "", accountEmail: "", clientId: "" };
  }
}

/** Client-generated channel id (ASCII alphanumeric, matches backend validation). */
export function createChannelId(): string {
  const bytes = new Uint8Array(12);
  if (typeof crypto !== "undefined" && typeof crypto.getRandomValues === "function") {
    crypto.getRandomValues(bytes);
  } else {
    for (let index = 0; index < bytes.length; index += 1) {
      bytes[index] = Math.floor(Math.random() * 256);
    }
  }
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export function backendLabel(kind: BackupBackendConfig["kind"], t: TFunction): string {
  return t(`settings.backup.backends.${kind}`);
}

export function channelDisplayName(
  channel: { name: string; backend: BackupBackendConfig },
  t: TFunction
): string {
  const name = channel.name.trim();
  return name.length > 0 ? name : backendLabel(channel.backend.kind, t);
}

export function backendRequiresSecret(backend: BackupBackendConfig): boolean {
  return backend.kind !== "folder";
}

export function isBackendConfigured(backend: BackupBackendConfig): boolean {
  switch (backend.kind) {
    case "webdav":
      return Boolean(backend.serverUrl.trim());
    case "folder":
      return Boolean(backend.path.trim());
    case "s3":
      return Boolean(backend.region.trim() && backend.bucket.trim() && backend.accessKeyId.trim());
    case "gdrive":
      return Boolean(backend.accountEmail.trim());
  }
}

export function isChannelSavedConfigured(channel: BackupChannel | undefined): boolean {
  if (!channel) return false;
  return (
    isBackendConfigured(channel.backend) &&
    (!backendRequiresSecret(channel.backend) || channel.hasSecret)
  );
}

export function getChannelFailureBadge(
  channel: BackupChannel,
  t: TFunction
): { label: string; variant: BadgeVariant } | null {
  if (!channel.lastError) return null;
  return { label: t("settings.backup.backupBadge.lastFailed"), variant: "danger" };
}

export function getBackupBadge(
  config: BackupConfig | null,
  t: TFunction,
  hydrated = true
): {
  label: string;
  variant: BadgeVariant;
} {
  if (!hydrated) {
    return { label: t("settings.backup.backupBadge.loading"), variant: "neutral" };
  }
  if (config?.lastError) {
    return { label: t("settings.backup.backupBadge.lastFailed"), variant: "danger" };
  }
  if (config?.lastBackupAt) {
    return { label: t("settings.backup.backupBadge.backedUp"), variant: "success" };
  }
  return { label: t("settings.backup.backupBadge.notBackedUp"), variant: "neutral" };
}

export function formatShortDateTime(ms: number): string {
  if (!ms) return "—";
  return formatDateTimeValue(ms, "short");
}

export type RestoreConfirmKey =
  | "settings.backup.restoreConfirm.overwriteWithSkipped"
  | "settings.backup.restoreConfirm.addWithSkipped"
  | "settings.backup.restoreConfirm.overwrite"
  | "settings.backup.restoreConfirm.add";

export function getRestoreConfirmKey(
  overwriteExisting: boolean,
  skippedCount: number
): RestoreConfirmKey {
  if (skippedCount > 0) {
    return overwriteExisting
      ? "settings.backup.restoreConfirm.overwriteWithSkipped"
      : "settings.backup.restoreConfirm.addWithSkipped";
  }
  return overwriteExisting
    ? "settings.backup.restoreConfirm.overwrite"
    : "settings.backup.restoreConfirm.add";
}

export function actionLabel(action: "add" | "overwrite" | "skip", t: TFunction): string {
  switch (action) {
    case "add":
      return t("settings.backup.actions.add");
    case "overwrite":
      return t("settings.backup.actions.overwrite");
    case "skip":
      return t("settings.backup.actions.skip");
  }
}

export function actionBadgeVariant(
  action: "add" | "overwrite" | "skip"
): "success" | "warning" | "neutral" {
  switch (action) {
    case "add":
      return "success";
    case "overwrite":
      return "warning";
    case "skip":
      return "neutral";
  }
}
