import { useCallback, useState } from "react";
import type { TFunction } from "i18next";
import { useLatestRequest } from "@/hooks/useLatestRequest";
import { showErrorToast } from "@/lib/toast";
import {
  getBackupConfig,
  getOverrides,
  listBackupSnapshots,
  previewBackupRestore,
  restoreBackupSnapshot,
} from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { BackupConfig, RemoteSnapshotInfo, RestorePreview } from "@/types/vanta";

export function useBackupRestore(
  onLatestConfig: (config: BackupConfig) => void,
  channelId: string,
  t: TFunction
) {
  const pushToast = useAppStore((s) => s.pushToast);
  const reloadProfiles = useAppStore((s) => s.reloadProfiles);
  const hydrateOverrides = useAppStore((s) => s.hydrateOverrides);
  const loadPolicyWorkspace = useAppStore((s) => s.loadPolicyWorkspace);
  const syncMihomoData = useAppStore((s) => s.syncMihomoData);

  const [snapshots, setSnapshots] = useState<RemoteSnapshotInfo[] | null>(null);
  const [snapshotsLoading, setSnapshotsLoading] = useState(false);
  const [snapshotsError, setSnapshotsError] = useState<string | null>(null);
  const [selectedFile, setSelectedFile] = useState<string | null>(null);
  const [overwriteExisting, setOverwriteExisting] = useState(true);
  const [passphrase, setPassphrase] = useState("");
  const [preview, setPreview] = useState<RestorePreview | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [confirmRestoreOpen, setConfirmRestoreOpen] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const snapshotsRequest = useLatestRequest();
  const previewRequest = useLatestRequest();

  const invalidatePreview = useCallback(() => {
    previewRequest.invalidate();
    setPreview(null);
    setPreviewLoading(false);
  }, [previewRequest]);

  const reset = useCallback(() => {
    snapshotsRequest.invalidate();
    setSnapshots(null);
    setSnapshotsLoading(false);
    setSnapshotsError(null);
    setSelectedFile(null);
    setOverwriteExisting(true);
    setPassphrase("");
    invalidatePreview();
    setConfirmRestoreOpen(false);
  }, [invalidatePreview, snapshotsRequest]);

  const loadSnapshots = useCallback(async () => {
    if (!channelId) return;
    const requestId = snapshotsRequest.begin();
    setSnapshotsLoading(true);
    setSnapshotsError(null);
    try {
      const rows = await listBackupSnapshots(channelId);
      if (!snapshotsRequest.isLatest(requestId)) return;
      setSnapshots(rows ?? []);
    } catch (err) {
      if (!snapshotsRequest.isLatest(requestId)) return;
      setSnapshots(null);
      setSnapshotsError(String(err));
    } finally {
      if (snapshotsRequest.isLatest(requestId)) {
        setSnapshotsLoading(false);
      }
    }
  }, [channelId, snapshotsRequest]);

  const selectFile = useCallback(
    (fileName: string) => {
      invalidatePreview();
      setConfirmRestoreOpen(false);
      setPassphrase("");
      setSelectedFile(fileName);
    },
    [invalidatePreview]
  );

  const chooseOverwrite = useCallback(
    (value: boolean) => {
      invalidatePreview();
      setConfirmRestoreOpen(false);
      setOverwriteExisting(value);
    },
    [invalidatePreview]
  );

  const handlePreview = useCallback(async () => {
    if (!selectedFile || previewLoading || !channelId) return;
    const requestId = previewRequest.begin();
    const fileName = selectedFile;
    const overwrite = overwriteExisting;
    setPreviewLoading(true);
    setConfirmRestoreOpen(false);
    try {
      const plan = await previewBackupRestore(
        channelId,
        fileName,
        overwrite,
        passphrase || undefined
      );
      if (!previewRequest.isLatest(requestId)) return;
      setPreview(plan);
    } catch (err) {
      if (!previewRequest.isLatest(requestId)) return;
      setPreview(null);
      showErrorToast(pushToast, t("settings.backup.toast.previewFailed"), err);
    } finally {
      if (previewRequest.isLatest(requestId)) {
        setPreviewLoading(false);
      }
    }
  }, [
    channelId,
    selectedFile,
    previewLoading,
    overwriteExisting,
    passphrase,
    previewRequest,
    pushToast,
    t,
  ]);

  const handleRestore = useCallback(async () => {
    if (!selectedFile || restoring || !channelId) return;
    setRestoring(true);
    try {
      const result = await restoreBackupSnapshot(
        channelId,
        selectedFile,
        overwriteExisting,
        passphrase || undefined
      );
      if (result) {
        const syntaxOnly = result.reloaded && !result.validatedWithMihomo;
        pushToast({
          title: t("settings.backup.toast.restoreComplete"),
          description: t(
            syntaxOnly
              ? "settings.backup.restoreResult.summarySyntaxOnly"
              : "settings.backup.restoreResult.summary",
            {
              count: result.applied,
              skipped: result.skipped,
            }
          ),
          variant: "success",
        });
        await reloadProfiles();
        const overrides = await getOverrides();
        if (overrides) hydrateOverrides(overrides);
        void loadPolicyWorkspace();
        void syncMihomoData();
        const latest = await getBackupConfig();
        if (latest) onLatestConfig(latest);
        setConfirmRestoreOpen(false);
        invalidatePreview();
        setSelectedFile(null);
        setPassphrase("");
      }
    } catch (err) {
      showErrorToast(pushToast, t("settings.backup.toast.restoreFailed"), err);
    } finally {
      setRestoring(false);
    }
  }, [
    channelId,
    selectedFile,
    restoring,
    overwriteExisting,
    passphrase,
    pushToast,
    reloadProfiles,
    hydrateOverrides,
    loadPolicyWorkspace,
    syncMihomoData,
    onLatestConfig,
    invalidatePreview,
    t,
  ]);

  const appliedCount = preview?.profiles.filter((profile) => profile.action !== "skip").length ?? 0;
  const skippedCount = (preview?.profiles.length ?? 0) - appliedCount;

  return {
    snapshots,
    snapshotsLoading,
    snapshotsError,
    selectedFile,
    overwriteExisting,
    passphrase,
    preview,
    previewLoading,
    confirmRestoreOpen,
    restoring,
    appliedCount,
    skippedCount,
    setPassphrase,
    setConfirmRestoreOpen,
    loadSnapshots,
    selectFile,
    chooseOverwrite,
    handlePreview,
    handleRestore,
    reset,
  };
}

export type BackupRestoreController = ReturnType<typeof useBackupRestore>;
