import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button, ConfirmDialog, Modal, ModalFooter, ModalHeader, Switch } from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { useAppStore } from "@/stores/useAppStore";
import type { ProfileMeta } from "@/types/vanta";
import { ProfileMetaModal } from "./ProfileMetaModal";
import { ProfileYamlModal } from "./ProfileYamlModal";

export function useProfileDialogs() {
  const composition = useAppStore((s) => s.composition);
  const deleteProfile = useAppStore((s) => s.deleteProfile);
  const rollbackProfile = useAppStore((s) => s.rollbackProfile);
  const [metaProfile, setMetaProfile] = useState<ProfileMeta | null>(null);
  const [yamlProfile, setYamlProfile] = useState<ProfileMeta | null>(null);
  const [deletingProfile, setDeletingProfile] = useState<ProfileMeta | null>(null);
  const [rollingBackProfile, setRollingBackProfile] = useState<ProfileMeta | null>(null);
  const [disableAutoUpdateOnRollback, setDisableAutoUpdateOnRollback] = useState(false);
  const { pending: deleting, run } = useAsyncAction();
  const { pending: rollingBack, run: runRollback } = useAsyncAction();

  const cancelDelete = () => {
    if (!deleting) setDeletingProfile(null);
  };

  const confirmDelete = () => {
    if (!deletingProfile) return;
    void run(async () => {
      await deleteProfile(deletingProfile.id);
      setDeletingProfile(null);
    });
  };

  const requestRollback = (profile: ProfileMeta) => {
    setDisableAutoUpdateOnRollback(false);
    setRollingBackProfile(profile);
  };

  const cancelRollback = () => {
    if (!rollingBack) setRollingBackProfile(null);
  };

  const confirmRollback = () => {
    if (!rollingBackProfile) return;
    void runRollback(async () => {
      const ok = await rollbackProfile(rollingBackProfile.id, disableAutoUpdateOnRollback);
      if (ok) setRollingBackProfile(null);
    });
  };

  return {
    composition,
    metaProfile,
    yamlProfile,
    deletingProfile,
    deleting,
    rollingBackProfile,
    rollingBack,
    disableAutoUpdateOnRollback,
    setDisableAutoUpdateOnRollback,
    openMeta: setMetaProfile,
    openYaml: setYamlProfile,
    requestDelete: setDeletingProfile,
    requestRollback,
    closeMeta: () => setMetaProfile(null),
    closeYaml: () => setYamlProfile(null),
    cancelDelete,
    confirmDelete,
    cancelRollback,
    confirmRollback,
  };
}

export type ProfileDialogsController = ReturnType<typeof useProfileDialogs>;

export function ProfileDialogs({ dialogs }: { dialogs: ProfileDialogsController }) {
  const { t } = useTranslation();
  const { deletingProfile, composition, deleting, rollingBackProfile, rollingBack } = dialogs;
  const isDeletingEnabled = Boolean(
    deletingProfile && composition.sources.some((source) => source.profileId === deletingProfile.id)
  );
  return (
    <>
      <ProfileMetaModal profile={dialogs.metaProfile} onClose={dialogs.closeMeta} />
      <ProfileYamlModal profile={dialogs.yamlProfile} onClose={dialogs.closeYaml} />
      <ConfirmDialog
        open={!!deletingProfile}
        title={t("profiles.delete.title", { name: deletingProfile?.name ?? "" })}
        description={
          isDeletingEnabled
            ? t("profiles.delete.activeDescription")
            : t("profiles.delete.description")
        }
        confirmText={t("profiles.delete.confirm")}
        loading={deleting}
        onCancel={dialogs.cancelDelete}
        onConfirm={dialogs.confirmDelete}
      />
      <Modal
        open={!!rollingBackProfile}
        onClose={dialogs.cancelRollback}
        ariaLabel={t("profiles.rollback.title", { name: rollingBackProfile?.name ?? "" })}
        className="w-full max-w-md"
      >
        <ModalHeader
          title={t("profiles.rollback.title", { name: rollingBackProfile?.name ?? "" })}
          onClose={dialogs.cancelRollback}
        />
        <div className="space-y-4 px-5 py-4 text-xs text-fg-secondary">
          <p className="leading-relaxed">{t("profiles.rollback.description")}</p>
          <div className="flex items-center justify-between gap-3 rounded-md border border-line bg-subtle/30 px-3 py-2.5">
            <span className="text-fg">{t("profiles.rollback.disableAutoUpdate")}</span>
            <Switch
              checked={dialogs.disableAutoUpdateOnRollback}
              disabled={rollingBack}
              onCheckedChange={dialogs.setDisableAutoUpdateOnRollback}
              label={t("profiles.rollback.disableAutoUpdate")}
            />
          </div>
        </div>
        <ModalFooter>
          <Button variant="ghost" disabled={rollingBack} onClick={dialogs.cancelRollback}>
            {t("ui.cancel")}
          </Button>
          <Button variant="primary" disabled={rollingBack} onClick={dialogs.confirmRollback}>
            {rollingBack ? t("profiles.rollback.rollingBack") : t("profiles.rollback.confirm")}
          </Button>
        </ModalFooter>
      </Modal>
    </>
  );
}
