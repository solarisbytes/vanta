import { useEffect, useRef, useState } from "react";
import { ChevronLeft, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  ConfirmDialog,
  CONTROL_MIN_WIDTH_CLASS,
  Icon,
  RightDrawer,
} from "@/components/ui";
import { cn } from "@/lib/cn";
import { SettingsSection } from "./SettingsSection";
import { SettingsRow, SettingsRowChevron } from "./SettingsRow";
import {
  BackupChannelForm,
  type ChannelFormHandle,
  type ChannelFormState,
} from "./backup/BackupChannelForm";
import { BackupConnectionTab } from "./backup/BackupConnectionTab";
import { BackupRestoreTab } from "./backup/BackupRestoreTab";
import { BackupTab as BackupAutoTab } from "./backup/BackupTab";
import {
  backendLabel,
  channelDisplayName,
  formatShortDateTime,
  getBackupBadge,
  getRestoreConfirmKey,
  isChannelSavedConfigured,
  type ConnectionView,
} from "./backup/backupViewModel";
import { formatRelativeTime } from "@/lib/format";
import { useBackupConfig } from "./backup/useBackupConfig";
import { useBackupRestore } from "./backup/useBackupRestore";

type DrawerMode = "backup" | "restore";

const INITIAL_FORM_STATE: ChannelFormState = { dirty: false, canSave: false, saving: false };
const LIST_VIEW: ConnectionView = { mode: "list" };

/**
 * Top-level backup entry in Settings: displays global backup status and opens
 * the backup / restore drawer (channels are managed inside the backup tab).
 */
export function BackupSection() {
  const { t } = useTranslation();
  const config = useBackupConfig(t);
  const channels = config.channels;

  const [drawerMode, setDrawerMode] = useState<DrawerMode | null>(null);
  const [open, setOpen] = useState(false);
  const [navDirection, setNavDirection] = useState<"forward" | "back">("forward");
  const [connectionView, setConnectionView] = useState<ConnectionView>(LIST_VIEW);
  const [formState, setFormState] = useState<ChannelFormState>(INITIAL_FORM_STATE);
  const [discardConfirmOpen, setDiscardConfirmOpen] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<{ id: string; name: string } | null>(null);
  const [restoreChannelId, setRestoreChannelId] = useState("");
  const pendingActionRef = useRef<(() => void) | null>(null);
  const formRef = useRef<ChannelFormHandle | null>(null);

  const inDetail = connectionView.mode !== "list";
  const isNew = connectionView.mode === "new";
  const editingChannel =
    connectionView.mode === "edit"
      ? channels.find((channel) => channel.id === connectionView.channelId)
      : undefined;
  const detailKind =
    connectionView.mode === "new"
      ? connectionView.kind
      : (editingChannel?.backend.kind ?? "webdav");

  const restoreChannel =
    channels.find((channel) => channel.id === restoreChannelId) ??
    channels.find((channel) => isChannelSavedConfigured(channel)) ??
    channels[0];
  const resolvedRestoreChannelId = restoreChannel?.id ?? "";
  const restoreReady = isChannelSavedConfigured(restoreChannel);

  const restore = useBackupRestore(config.applyLatestConfig, resolvedRestoreChannelId, t);
  const { reset: resetRestore, loadSnapshots } = restore;

  // Channel vanished (e.g. deleted elsewhere): fall back to the list.
  useEffect(() => {
    if (connectionView.mode === "edit" && config.hydrated && !editingChannel) {
      setConnectionView(LIST_VIEW);
    }
  }, [config.hydrated, connectionView.mode, editingChannel]);

  // Restore is a one-off action against the chosen source channel: reset stale
  // state and reload snapshots whenever the restore drawer/channel becomes active.
  useEffect(() => {
    if (!open || drawerMode !== "restore") return;
    resetRestore();
    if (restoreReady) void loadSnapshots();
  }, [drawerMode, open, resetRestore, resolvedRestoreChannelId, restoreReady, loadSnapshots]);

  const drawerBusy =
    config.busyAction === "backup" ||
    config.busyAction === "delete" ||
    config.busyAction === "save" ||
    restore.restoring;
  const entryBadge = getBackupBadge(config.config, t, config.hydrated);
  const backupDescription = config.config?.lastBackupAt
    ? t("settings.backup.backup.lastBackupAt", {
        time: formatRelativeTime(config.config.lastBackupAt),
      })
    : undefined;
  const lastRestoreChannel = config.config?.lastRestoreChannelId
    ? channels.find((channel) => channel.id === config.config?.lastRestoreChannelId)
    : undefined;
  const restoreDescription = config.config?.lastRestoreSnapshotAt
    ? lastRestoreChannel
      ? t("settings.backup.lastRestoreWithChannel", {
          channel: channelDisplayName(lastRestoreChannel, t),
          time: formatShortDateTime(config.config.lastRestoreSnapshotAt),
        })
      : t("settings.backup.lastRestore", {
          time: formatShortDateTime(config.config.lastRestoreSnapshotAt),
        })
    : undefined;

  const resetDetailState = () => {
    setConnectionView(LIST_VIEW);
    setFormState(INITIAL_FORM_STATE);
    formRef.current = null;
  };

  const goBackToList = () => {
    setNavDirection("back");
    resetDetailState();
  };

  const runWithDiscardGuard = (action: () => void) => {
    if (inDetail && formState.dirty) {
      pendingActionRef.current = action;
      setDiscardConfirmOpen(true);
      return;
    }
    action();
  };

  const closeDrawer = () => {
    if (drawerBusy) return;
    runWithDiscardGuard(() => {
      resetRestore();
      resetDetailState();
      setRestoreChannelId("");
      setOpen(false);
    });
  };

  const openDrawer = (mode: DrawerMode) => {
    resetRestore();
    resetDetailState();
    setNavDirection("forward");
    setRestoreChannelId("");
    setDrawerMode(mode);
    setOpen(true);
  };

  const handleViewChange = (view: ConnectionView) => {
    if (view.mode === "list") {
      runWithDiscardGuard(() => {
        goBackToList();
      });
      return;
    }
    setNavDirection("forward");
    setFormState(INITIAL_FORM_STATE);
    setConnectionView(view);
  };

  const restoreConfirmDescription = t(
    getRestoreConfirmKey(restore.overwriteExisting, restore.skippedCount),
    {
      count: restore.appliedCount,
      skipped: restore.skippedCount,
    }
  );

  const renderContent = () => {
    if (!drawerMode) return null;
    if (inDetail) {
      if (!isNew && !editingChannel) return null;
      return (
        <BackupChannelForm
          key={isNew ? `new-${detailKind}` : editingChannel?.id}
          ref={formRef}
          config={config}
          kind={detailKind}
          channel={isNew ? undefined : editingChannel}
          onStateChange={setFormState}
          onSaved={() => {
            goBackToList();
          }}
        />
      );
    }
    if (drawerMode === "backup") {
      return (
        <div className="space-y-4">
          <BackupAutoTab config={config} />
          <div className="space-y-3 border-t border-line pt-4">
            <BackupConnectionTab config={config} onViewChange={handleViewChange} />
            <p className="text-caption leading-relaxed text-fg-muted">
              {t("settings.backup.backup.targetsHint")}
            </p>
          </div>
        </div>
      );
    }
    return (
      <BackupRestoreTab
        restore={restore}
        channels={channels}
        channelId={resolvedRestoreChannelId}
        onChannelChange={setRestoreChannelId}
        ready={restoreReady}
      />
    );
  };

  const renderFooter = () => {
    if (!inDetail) return undefined;
    return (
      <>
        {editingChannel && (
          <Button
            variant="ghost"
            className="mr-auto text-danger hover:bg-danger-soft"
            disabled={config.busyAction !== null}
            onClick={() =>
              setDeleteTarget({
                id: editingChannel.id,
                name: channelDisplayName(editingChannel, t),
              })
            }
          >
            <Icon icon={Trash2} />
            {t("settings.backup.channels.delete")}
          </Button>
        )}
        <Button
          variant="secondary"
          className={cn(CONTROL_MIN_WIDTH_CLASS, !editingChannel && "mr-auto")}
          disabled={config.busyAction !== null}
          onClick={() => formRef.current?.test()}
        >
          {config.busyAction === "test"
            ? t("settings.backup.connection.testing")
            : t("settings.backup.connection.test")}
        </Button>
        <Button
          variant="secondary"
          className={CONTROL_MIN_WIDTH_CLASS}
          disabled={config.busyAction === "save" || config.busyAction === "delete"}
          onClick={() => runWithDiscardGuard(() => goBackToList())}
        >
          {t("settings.common.cancel")}
        </Button>
        <Button
          variant="primary"
          className={CONTROL_MIN_WIDTH_CLASS}
          disabled={!formState.canSave}
          onClick={() => formRef.current?.submit()}
        >
          {formState.saving ? t("settings.backup.connection.saving") : t("settings.common.save")}
        </Button>
      </>
    );
  };

  let headerTitle = "";
  if (inDetail) {
    if (isNew) headerTitle = t("settings.backup.channels.newTitle");
    else if (editingChannel) headerTitle = channelDisplayName(editingChannel, t);
  } else if (drawerMode === "restore") {
    headerTitle = t("settings.backup.tabs.restore");
  } else if (drawerMode === "backup") {
    headerTitle = t("settings.backup.tabs.backup");
  }

  let viewKey = `list-${drawerMode ?? "backup"}`;
  if (inDetail) {
    viewKey = isNew ? `new-${detailKind}` : `edit-${editingChannel?.id ?? ""}`;
  }

  return (
    <>
      <SettingsSection label={t("settings.backup.rowTitle")} id="settings-backup">
        <SettingsRow
          title={t("settings.backup.tabs.backup")}
          description={backupDescription}
          onClick={config.desktop ? () => openDrawer("backup") : undefined}
        >
          <span className="flex shrink-0 items-center gap-2">
            {config.desktop ? (
              <>
                <Badge variant={entryBadge.variant}>{entryBadge.label}</Badge>
                <SettingsRowChevron />
              </>
            ) : (
              <Badge variant="neutral">{t("settings.backup.desktopOnly")}</Badge>
            )}
          </span>
        </SettingsRow>
        <SettingsRow
          title={t("settings.backup.tabs.restore")}
          description={restoreDescription}
          onClick={config.desktop ? () => openDrawer("restore") : undefined}
        >
          <span className="flex shrink-0 items-center gap-2">
            {config.desktop ? (
              <SettingsRowChevron />
            ) : (
              <Badge variant="neutral">{t("settings.backup.desktopOnly")}</Badge>
            )}
          </span>
        </SettingsRow>
      </SettingsSection>

      {config.desktop ? (
        <RightDrawer
          open={open}
          onClose={closeDrawer}
          closeDisabled={drawerBusy}
          title={headerTitle}
          leading={
            inDetail ? (
              <Button
                variant="ghost"
                className="-ml-1.5 gap-1 pr-2 pl-1.5"
                onClick={() => runWithDiscardGuard(() => goBackToList())}
              >
                <Icon icon={ChevronLeft} size="md" />
                {t("settings.backup.channels.back")}
              </Button>
            ) : undefined
          }
          trailing={
            inDetail && headerTitle !== backendLabel(detailKind, t) ? (
              <Badge variant="neutral">{backendLabel(detailKind, t)}</Badge>
            ) : undefined
          }
          ariaLabel={headerTitle}
          closeLabel={t("settings.backup.modal.closeLabel")}
          footer={renderFooter()}
        >
          <div
            key={viewKey}
            className={cn(navDirection === "forward" ? "view-enter-forward" : "view-enter-back")}
          >
            {renderContent()}
          </div>
        </RightDrawer>
      ) : null}

      <ConfirmDialog
        open={discardConfirmOpen}
        title={t("settings.backup.channels.discardTitle")}
        description={t("settings.backup.channels.discardDescription")}
        confirmText={t("settings.backup.channels.discardConfirm")}
        cancelText={t("settings.common.cancel")}
        onCancel={() => {
          pendingActionRef.current = null;
          setDiscardConfirmOpen(false);
        }}
        onConfirm={() => {
          setDiscardConfirmOpen(false);
          const action = pendingActionRef.current;
          pendingActionRef.current = null;
          action?.();
        }}
      />

      <ConfirmDialog
        open={deleteTarget !== null}
        title={t("settings.backup.channels.deleteConfirmTitle")}
        description={
          deleteTarget
            ? t("settings.backup.channels.deleteConfirmDescription", {
                name: deleteTarget.name,
              })
            : ""
        }
        confirmText={t("settings.backup.channels.delete")}
        cancelText={t("settings.common.cancel")}
        loading={config.busyAction === "delete"}
        onCancel={() => {
          if (config.busyAction !== "delete") setDeleteTarget(null);
        }}
        onConfirm={() => {
          const target = deleteTarget;
          if (!target) return;
          void config.deleteChannel(target.id).then((ok) => {
            if (ok) {
              setDeleteTarget(null);
              goBackToList();
            }
          });
        }}
      />

      <ConfirmDialog
        open={restore.confirmRestoreOpen}
        title={t("settings.backup.restoreConfirm.title")}
        description={restoreConfirmDescription}
        confirmText={t("settings.backup.restoreConfirm.confirm")}
        cancelText={t("settings.common.cancel")}
        loading={restore.restoring}
        onCancel={() => {
          if (!restore.restoring) restore.setConfirmRestoreOpen(false);
        }}
        onConfirm={() => void restore.handleRestore()}
      />
    </>
  );
}
