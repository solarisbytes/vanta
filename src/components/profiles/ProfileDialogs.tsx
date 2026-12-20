import { useState } from "react";
import { useTranslation } from "react-i18next";
import { ConfirmDialog } from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { useAppStore } from "@/stores/useAppStore";
import type { ProfileMeta } from "@/types/vanta";
import { ProfileMetaModal } from "./ProfileMetaModal";
import { ProfileYamlModal } from "./ProfileYamlModal";

export function useProfileDialogs() {
  const composition = useAppStore((s) => s.composition);
  const deleteProfile = useAppStore((s) => s.deleteProfile);
  const [metaProfile, setMetaProfile] = useState<ProfileMeta | null>(null);
  const [yamlProfile, setYamlProfile] = useState<ProfileMeta | null>(null);
  const [deletingProfile, setDeletingProfile] = useState<ProfileMeta | null>(null);
  const { pending: deleting, run } = useAsyncAction();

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

  return {
    composition,
    metaProfile,
    yamlProfile,
    deletingProfile,
    deleting,
    openMeta: setMetaProfile,
    openYaml: setYamlProfile,
    requestDelete: setDeletingProfile,
    closeMeta: () => setMetaProfile(null),
    closeYaml: () => setYamlProfile(null),
    cancelDelete,
    confirmDelete,
  };
}

export type ProfileDialogsController = ReturnType<typeof useProfileDialogs>;

export function ProfileDialogs({ dialogs }: { dialogs: ProfileDialogsController }) {
  const { t } = useTranslation();
  const { deletingProfile, composition, deleting } = dialogs;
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
    </>
  );
}
