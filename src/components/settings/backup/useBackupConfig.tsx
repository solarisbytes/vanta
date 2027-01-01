import { useCallback, useEffect, useRef, useState } from "react";
import type { TFunction } from "i18next";
import { showErrorToast } from "@/lib/toast";
import { formatBytes } from "@/lib/format";
import {
  backupNow,
  getBackupConfig,
  isTauriRuntime,
  saveBackupConfig,
  testBackupConnection,
} from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type {
  BackupBackendConfig,
  BackupChannel,
  BackupChannelFailure,
  BackupConfig,
  BackupConfigPatch,
  BackupResult,
} from "@/types/vanta";
import { channelDisplayName, isChannelSavedConfigured, type BusyAction } from "./backupViewModel";
import {
  beginBackupConfigRead,
  beginBackupConfigWrite,
  endBackupConfigWrite,
  enqueueBackupConfigWrite,
  isBackupConfigReadCurrent,
  setBackupConfigSnapshot,
  useBackupConfigSnapshot,
} from "./backupConfigStore";

function buildBackupSummary(result: BackupResult, t: TFunction): string {
  const prunedText =
    result.pruned > 0 ? t("settings.backup.backup.pruned", { count: result.pruned }) : "";
  return t(
    result.pruned > 0
      ? "settings.backup.backup.summaryWithPruned"
      : "settings.backup.backup.summary",
    {
      count: result.profileCount,
      size: formatBytes(result.sizeBytes),
      pruned: prunedText,
    }
  );
}

function formatFailureList(
  failures: BackupChannelFailure[],
  channels: BackupChannel[],
  t: TFunction
): string {
  return failures
    .map((failure) => {
      const channel = channels.find((item) => item.id === failure.channelId);
      const name = channel ? channelDisplayName(channel, t) : failure.channelId;
      return `${name}: ${failure.error}`;
    })
    .join("; ");
}

export interface BackupChannelInput {
  /** Existing channel id, or a fresh client-generated id for a new channel. */
  id: string;
  name: string;
  backend: BackupBackendConfig;
  secret: string;
  clearSecret?: boolean;
  isNew: boolean;
}

export function useBackupConfig(t: TFunction) {
  const desktop = isTauriRuntime();
  const pushToast = useAppStore((s) => s.pushToast);

  const config = useBackupConfigSnapshot();
  const [autoBackup, setAutoBackup] = useState(false);
  const [intervalHours, setIntervalHours] = useState(24);
  const [keepSnapshots, setKeepSnapshots] = useState(3);
  const [busyAction, setBusyAction] = useState<BusyAction | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [backingUpChannelId, setBackingUpChannelId] = useState<string | null>(null);
  const refreshSeq = useRef(0);
  const autoBackupChangeSeq = useRef(0);
  const intervalChangeSeq = useRef(0);
  const keepSnapshotsChangeSeq = useRef(0);

  const applyServerView = useCallback((view: BackupConfig) => {
    setBackupConfigSnapshot(view);
    setAutoBackup(view.autoBackup);
    setIntervalHours(view.intervalHours);
    setKeepSnapshots(view.keepSnapshots);
  }, []);

  const refreshConfig = useCallback(async () => {
    const requestId = ++refreshSeq.current;
    const readToken = beginBackupConfigRead();
    const latest = await getBackupConfig();
    if (!latest) return;
    // A write started/finished while this read was in flight: its response is
    // newer than this snapshot, so never apply the stale view.
    if (requestId !== refreshSeq.current) return;
    if (!isBackupConfigReadCurrent(readToken)) return;
    applyServerView(latest);
  }, [applyServerView]);

  // Keep the optimistic auto-backup settings in sync when the shared snapshot
  // changes from another surface (e.g. the automation section saves it).
  useEffect(() => {
    if (!config) return;
    setAutoBackup(config.autoBackup);
    setIntervalHours(config.intervalHours);
    setKeepSnapshots(config.keepSnapshots);
  }, [config]);

  const saveChannel = useCallback(
    (input: BackupChannelInput): Promise<BackupChannel | null> =>
      enqueueBackupConfigWrite(async () => {
        beginBackupConfigWrite();
        setBusyAction("save");
        try {
          const view = await saveBackupConfig({
            upsertChannel: {
              id: input.id,
              name: input.name,
              backend: input.backend,
              secret: input.secret.length > 0 ? input.secret : undefined,
              clearSecret: input.clearSecret,
            },
          });
          if (!view) return null;
          applyServerView(view);
          pushToast({ title: t("settings.backup.toast.saved"), variant: "success" });
          return view.channels.find((channel) => channel.id === input.id) ?? null;
        } catch (err) {
          showErrorToast(pushToast, t("settings.backup.toast.saveFailed"), err);
          return null;
        } finally {
          endBackupConfigWrite();
          setBusyAction(null);
        }
      }),
    [applyServerView, pushToast, t]
  );

  const deleteChannel = useCallback(
    (id: string): Promise<boolean> =>
      enqueueBackupConfigWrite(async () => {
        beginBackupConfigWrite();
        setBusyAction("delete");
        try {
          const view = await saveBackupConfig({ deleteChannelIds: [id] });
          if (!view) return false;
          applyServerView(view);
          return true;
        } catch (err) {
          showErrorToast(pushToast, t("settings.backup.toast.saveFailed"), err);
          return false;
        } finally {
          endBackupConfigWrite();
          setBusyAction(null);
        }
      }),
    [applyServerView, pushToast, t]
  );

  const testChannel = useCallback(
    async (input: BackupChannelInput) => {
      setBusyAction("test");
      try {
        await testBackupConnection(
          input.backend,
          input.secret.length > 0 ? input.secret : undefined,
          input.isNew ? undefined : input.id
        );
        pushToast({
          title: t("settings.backup.toast.connectionSuccess"),
          description: t("settings.backup.toast.serverReachable"),
          variant: "success",
        });
      } catch (err) {
        showErrorToast(pushToast, t("settings.backup.toast.connectionFailed"), err);
      } finally {
        setBusyAction(null);
      }
    },
    [pushToast, t]
  );

  const persistGlobal = useCallback(
    (patch: BackupConfigPatch): Promise<boolean> =>
      enqueueBackupConfigWrite(async () => {
        beginBackupConfigWrite();
        setBusyAction("settings");
        try {
          const view = await saveBackupConfig(patch);
          if (!view) return false;
          applyServerView(view);
          return true;
        } catch (err) {
          showErrorToast(pushToast, t("settings.backup.toast.saveFailed"), err);
          return false;
        } finally {
          endBackupConfigWrite();
          setBusyAction(null);
        }
      }),
    [applyServerView, pushToast, t]
  );

  const changeAutoBackup = useCallback(
    (value: boolean) => {
      const changeSeq = ++autoBackupChangeSeq.current;
      setAutoBackup(value);
      void persistGlobal({ autoBackup: value }).then((ok) => {
        // A newer change owns the optimistic value; only revert if this is
        // still the latest request for the field.
        if (!ok && changeSeq === autoBackupChangeSeq.current) setAutoBackup(!value);
      });
    },
    [persistGlobal]
  );

  const changeIntervalHours = useCallback(
    (value: number) => {
      const changeSeq = ++intervalChangeSeq.current;
      const previous = intervalHours;
      setIntervalHours(value);
      void persistGlobal({ intervalHours: value }).then((ok) => {
        if (!ok && changeSeq === intervalChangeSeq.current) setIntervalHours(previous);
      });
    },
    [intervalHours, persistGlobal]
  );

  const changeKeepSnapshots = useCallback(
    (value: number) => {
      const changeSeq = ++keepSnapshotsChangeSeq.current;
      const previous = keepSnapshots;
      setKeepSnapshots(value);
      void persistGlobal({ keepSnapshots: value }).then((ok) => {
        if (!ok && changeSeq === keepSnapshotsChangeSeq.current) setKeepSnapshots(previous);
      });
    },
    [keepSnapshots, persistGlobal]
  );

  const backupChannel = useCallback(
    async (channelId: string) => {
      setBusyAction("backup");
      setBackingUpChannelId(channelId);
      try {
        const result = await backupNow(channelId);
        if (result) {
          const summary = buildBackupSummary(result, t);
          const channel = config?.channels.find((item) => item.id === channelId);
          const name = channel ? channelDisplayName(channel, t) : channelId;
          pushToast({
            title: t("settings.backup.toast.backupComplete"),
            description: `${name} · ${summary}`,
            variant: "success",
          });
        }
      } catch (err) {
        showErrorToast(pushToast, t("settings.backup.toast.backupFailed"), err);
      } finally {
        setBackingUpChannelId(null);
        setBusyAction(null);
        await refreshConfig();
      }
    },
    [config, pushToast, refreshConfig, t]
  );

  const handleBackupNow = useCallback(async () => {
    setBusyAction("backup");
    setBackingUpChannelId(null);
    setActionError(null);
    try {
      const result = await backupNow();
      if (result) {
        const summary = buildBackupSummary(result, t);
        const failures = result.failedChannels ?? [];
        if (failures.length > 0) {
          const failureList = formatFailureList(failures, config?.channels ?? [], t);
          setActionError(failureList);
          pushToast({
            title: t("settings.backup.toast.backupPartial", {
              succeeded: result.succeededChannelIds?.length ?? 0,
              count: failures.length,
            }),
            description: `${summary} · ${failureList}`,
            variant: "warning",
          });
        } else {
          pushToast({
            title: t("settings.backup.toast.backupComplete"),
            description: summary,
            variant: "success",
          });
        }
      }
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      setActionError(message);
      showErrorToast(pushToast, t("settings.backup.toast.backupFailed"), err);
    } finally {
      setBusyAction(null);
      await refreshConfig();
    }
  }, [config, pushToast, refreshConfig, t]);

  const applyLatestConfig = useCallback(
    (next: BackupConfig) => {
      applyServerView(next);
    },
    [applyServerView]
  );

  const channels = config?.channels ?? [];
  const anyChannelReady = channels.some((channel) => isChannelSavedConfigured(channel));
  const hydrated = !desktop || config !== null;

  return {
    desktop,
    hydrated,
    config,
    channels,
    anyChannelReady,
    autoBackup,
    intervalHours,
    keepSnapshots,
    busyAction,
    actionError,
    backingUpChannelId,
    saveChannel,
    deleteChannel,
    testChannel,
    changeAutoBackup,
    changeIntervalHours,
    changeKeepSnapshots,
    persistGlobal,
    refreshConfig,
    handleBackupNow,
    backupChannel,
    applyLatestConfig,
  };
}

export type BackupConfigController = ReturnType<typeof useBackupConfig>;
