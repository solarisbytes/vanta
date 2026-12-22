import { useEffect, useRef } from "react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  EmptyState,
  FormField,
  InlineAlert,
  Input,
  ListGroup,
  ListRow,
  Select,
  Switch,
} from "@/components/ui";
import type { BackupChannel, RemoteSnapshotInfo } from "@/types/vanta";
import { SettingsRowChevron } from "../SettingsRow";
import {
  actionBadgeVariant,
  actionLabel,
  channelDisplayName,
  formatShortDateTime,
} from "./backupViewModel";
import type { BackupRestoreController } from "./useBackupRestore";

function snapshotDeviceLabel(snapshot: RemoteSnapshotInfo, t: TFunction): string {
  if (snapshot.isCurrentDevice) return t("settings.backup.restore.currentDevice");
  return t("settings.backup.restore.otherDevice", { id: snapshot.deviceId.slice(0, 8) });
}

export function BackupRestoreTab({
  restore,
  channels,
  channelId,
  onChannelChange,
  ready,
  passphraseChangedAt,
}: {
  restore: BackupRestoreController;
  channels: BackupChannel[];
  channelId: string;
  onChannelChange: (channelId: string) => void;
  ready: boolean;
  passphraseChangedAt: number;
}) {
  const { t } = useTranslation();
  const previewRef = useRef<HTMLDivElement>(null);
  const {
    snapshots,
    snapshotsLoading,
    snapshotsError,
    selectedFile,
    overwriteExisting,
    passphrase,
    preview,
    previewLoading,
    appliedCount,
    skippedCount,
    setPassphrase,
    setConfirmRestoreOpen,
    loadSnapshots,
    selectFile,
    chooseOverwrite,
    handlePreview,
  } = restore;
  const selectedSnapshot = snapshots?.find((item) => item.fileName === selectedFile) ?? null;
  const needsOldPassphrase = (snapshot: RemoteSnapshotInfo) =>
    snapshot.isCurrentDevice &&
    snapshot.encrypted &&
    passphraseChangedAt > 0 &&
    snapshot.createdAt < passphraseChangedAt;
  const selectedNeedsOldPassphrase =
    selectedSnapshot !== null && needsOldPassphrase(selectedSnapshot);

  // Preview results render below the trigger, which can sit below the drawer
  // fold: bring them into view so the click always has visible feedback.
  useEffect(() => {
    if (preview) previewRef.current?.scrollIntoView({ behavior: "smooth", block: "nearest" });
  }, [preview]);

  if (channels.length === 0) {
    return <p className="text-xs text-fg-muted">{t("settings.backup.restore.noChannels")}</p>;
  }

  return (
    <div className="space-y-3">
      <div className="flex items-end gap-3">
        <FormField
          label={t("settings.backup.restore.sourceChannelLabel")}
          className="min-w-0 flex-1"
        >
          <Select
            aria-label={t("settings.backup.restore.sourceChannelLabel")}
            value={channelId}
            onChange={(event) => onChannelChange(event.target.value)}
          >
            {channels.map((channel) => (
              <option key={channel.id} value={channel.id}>
                {channelDisplayName(channel, t)}
              </option>
            ))}
          </Select>
        </FormField>
        <Button
          variant="secondary"
          className="shrink-0"
          disabled={snapshotsLoading || !ready}
          onClick={() => void loadSnapshots()}
        >
          {snapshotsLoading
            ? t("settings.backup.restore.refreshing")
            : t("settings.backup.restore.refresh")}
        </Button>
      </div>
      <p className="text-caption leading-relaxed text-fg-muted">
        {t("settings.backup.restore.sourceChannelHint")}
      </p>

      {!ready && <p className="text-xs text-fg-muted">{t("settings.backup.restore.noChannels")}</p>}

      {ready && snapshotsLoading && !snapshots && (
        <EmptyState className="py-6">{t("settings.backup.restore.loading")}</EmptyState>
      )}

      {ready && snapshotsError && (
        <InlineAlert
          className="flex-col p-3"
          action={
            <Button variant="secondary" onClick={() => void loadSnapshots()}>
              {t("settings.backup.restore.retry")}
            </Button>
          }
        >
          {snapshotsError}
        </InlineAlert>
      )}

      {ready && !snapshotsLoading && !snapshotsError && snapshots?.length === 0 && (
        <EmptyState className="py-6">{t("settings.backup.restore.empty")}</EmptyState>
      )}

      {ready && snapshots && snapshots.length > 0 && (
        <ListGroup>
          {snapshots.map((snapshot) => {
            const selected = selectedFile === snapshot.fileName;
            return (
              <ListRow
                key={snapshot.fileName}
                as="button"
                interactive
                selected={selected}
                title={snapshot.fileName}
                onClick={() => selectFile(snapshot.fileName)}
              >
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-body leading-5 font-medium text-fg">
                    {formatShortDateTime(snapshot.createdAt)}
                  </span>
                  <span className="mt-0.5 flex min-w-0 items-center gap-1.5 text-caption leading-4 text-fg-muted">
                    <span className="truncate">{snapshotDeviceLabel(snapshot, t)}</span>
                    <span aria-hidden="true">·</span>
                    <span className="shrink-0 font-mono">{snapshot.revision}</span>
                  </span>
                </span>
                <span className="flex shrink-0 items-center gap-2">
                  {needsOldPassphrase(snapshot) && (
                    <Badge variant="warning" className="shrink-0">
                      {t("settings.backup.restore.oldPassphraseBadge")}
                    </Badge>
                  )}
                  <Badge variant={snapshot.encrypted ? "success" : "neutral"} className="shrink-0">
                    {snapshot.encrypted
                      ? t("settings.backup.restore.encryptedBadge")
                      : t("settings.backup.restore.plaintextBadge")}
                  </Badge>
                  {snapshot.isCurrentDevice && (
                    <Badge variant="neutral" className="shrink-0">
                      {t("settings.backup.restore.currentDevice")}
                    </Badge>
                  )}
                  <SettingsRowChevron />
                </span>
              </ListRow>
            );
          })}
        </ListGroup>
      )}

      {ready && selectedFile && (
        <>
          <div className="space-y-2 border-t border-line pt-3">
            <div className="flex items-center justify-between gap-4">
              <div className="min-w-0 text-body font-medium text-fg">
                {t("settings.backup.restore.overwriteTitle")}
              </div>
              <Switch
                checked={overwriteExisting}
                onCheckedChange={chooseOverwrite}
                label={t("settings.backup.restore.overwriteTitle")}
              />
            </div>
            {selectedNeedsOldPassphrase && (
              <InlineAlert variant="warning">
                {t("settings.backup.restore.oldPassphraseWarning")}
              </InlineAlert>
            )}
            {selectedSnapshot?.encrypted && (
              <FormField
                label={t("settings.backup.restore.passphraseLabel")}
                hint={t("settings.backup.restore.passphraseHint")}
              >
                <Input
                  type="password"
                  value={passphrase}
                  onChange={(event) => setPassphrase(event.target.value)}
                  placeholder={t("settings.backup.restore.passphrasePlaceholder")}
                />
              </FormField>
            )}
            <div className="flex items-center gap-2">
              <Button
                variant="primary"
                disabled={previewLoading}
                onClick={() => void handlePreview()}
              >
                {previewLoading
                  ? t("settings.backup.restore.previewLoading")
                  : t("settings.backup.restore.preview")}
              </Button>
              <span className="text-caption text-fg-muted">
                {t("settings.backup.restore.previewHint")}
              </span>
            </div>
          </div>

          {preview && (
            <div
              ref={previewRef}
              className="space-y-2 rounded-md border border-line bg-subtle/30 p-3"
            >
              <div className="text-xs text-fg-secondary">
                {t("settings.backup.restore.summary", {
                  applied: appliedCount,
                  skipped: skippedCount,
                })}
              </div>
              {preview.profiles.length === 0 && (
                <div className="text-caption text-fg-muted">
                  {t("settings.backup.restore.noProfiles")}
                </div>
              )}
              {preview.diagnostics.length > 0 && (
                <InlineAlert className="text-caption">
                  <div className="space-y-0.5">
                    {preview.diagnostics.map((diag, index) => (
                      <div key={`${diag.owner.kind}:${diag.owner.id}:${diag.code}:${index}`}>
                        {diag.message}
                      </div>
                    ))}
                  </div>
                </InlineAlert>
              )}
              <div className="max-h-44 space-y-1 overflow-y-auto">
                {preview.profiles.map((profile) => (
                  <div key={profile.id} className="flex items-center justify-between gap-3 py-0.5">
                    <span className="min-w-0">
                      <span className="block truncate text-xs text-fg">{profile.name}</span>
                      <span className="block text-caption text-fg-muted">
                        {profile.type === "remote"
                          ? t("settings.backup.restore.typeRemote")
                          : t("settings.backup.restore.typeLocal")}
                      </span>
                    </span>
                    <Badge variant={actionBadgeVariant(profile.action)}>
                      {actionLabel(profile.action, t)}
                    </Badge>
                  </div>
                ))}
              </div>
              {appliedCount > 0 ? (
                <div className="flex justify-end pt-1">
                  <Button
                    variant="primary"
                    disabled={previewLoading || !preview}
                    onClick={() => setConfirmRestoreOpen(true)}
                  >
                    {t("settings.backup.restore.confirm")}
                  </Button>
                </div>
              ) : (
                skippedCount > 0 && (
                  <p className="text-caption leading-relaxed text-warning">
                    {t("settings.backup.restore.allSkipped")}
                  </p>
                )
              )}
            </div>
          )}
        </>
      )}
    </div>
  );
}
