import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Button,
  FormField,
  InlineAlert,
  Input,
  Modal,
  ModalFooter,
  ModalHeader,
  Textarea,
} from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { formatHeaderLines, parseHeaderLines } from "@/lib/subscriptionHeaders";
import { useAppStore } from "@/stores/useAppStore";
import type { ProfileMeta } from "@/types/vanta";

export function ProfileMetaModal({
  profile,
  onClose,
}: {
  profile: ProfileMeta | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const updateProfileMeta = useAppStore((s) => s.updateProfileMeta);
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [headersText, setHeadersText] = useState("");
  const { pending: saving, run } = useAsyncAction();
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!profile) return;
    setName(profile.name);
    setUrl(profile.url ?? "");
    setHeadersText(formatHeaderLines(profile.headers));
    setError(null);
  }, [profile]);

  if (!profile) return null;

  const isRemote = profile.type === "remote";
  const modalTitle = isRemote ? t("profiles.meta.remoteTitle") : t("profiles.meta.localTitle");
  const close = () => {
    if (!saving) onClose();
  };

  const handleSave = () => {
    if (saving || !name.trim()) return;
    setError(null);
    void run(async () => {
      const result = await updateProfileMeta(
        profile.id,
        name,
        isRemote ? url : undefined,
        isRemote ? parseHeaderLines(headersText) : undefined
      );
      if (result.ok) {
        onClose();
      } else {
        setError(result.error || t("profiles.errors.saveFailed"));
      }
    });
  };

  return (
    <Modal
      open
      onClose={close}
      ariaLabel={modalTitle}
      className="flex w-full max-w-md flex-col overflow-hidden"
    >
      <ModalHeader title={modalTitle} onClose={onClose} closeDisabled={saving} />
      <div className="space-y-3.5 p-5">
        <FormField label={t("profiles.fields.displayName")} htmlFor="profile-meta-name">
          <Input
            id="profile-meta-name"
            autoFocus
            value={name}
            disabled={saving}
            onChange={(e) => setName(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && handleSave()}
            size="lg"
          />
        </FormField>
        {isRemote && (
          <>
            <FormField label={t("profiles.fields.url")} htmlFor="profile-meta-url">
              <Input
                id="profile-meta-url"
                value={url}
                disabled={saving}
                onChange={(e) => setUrl(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && handleSave()}
                size="lg"
                mono
              />
            </FormField>
            <FormField label={t("profiles.fields.headers")} htmlFor="profile-meta-headers">
              <Textarea
                id="profile-meta-headers"
                value={headersText}
                disabled={saving}
                onChange={(e) => setHeadersText(e.target.value)}
                placeholder={t("profiles.fields.headersPlaceholder")}
                mono
                className="min-h-16 bg-subtle text-caption"
              />
              <p className="mt-1 text-caption leading-4 text-fg-muted">
                {t("profiles.fields.headersHint")}
              </p>
            </FormField>
          </>
        )}
        {error && <InlineAlert>{error}</InlineAlert>}
      </div>
      <ModalFooter>
        <Button variant="secondary" disabled={saving} onClick={onClose}>
          {t("profiles.actions.cancel")}
        </Button>
        <Button variant="primary" disabled={saving || !name.trim()} onClick={handleSave}>
          {saving ? t("profiles.actions.saving") : t("profiles.actions.save")}
        </Button>
      </ModalFooter>
    </Modal>
  );
}
