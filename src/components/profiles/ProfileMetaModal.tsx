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
  SegmentedControl,
  Textarea,
} from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { mergeUserAgentHeader, splitUserAgentHeader } from "@/lib/profileHeaders";
import { useAppStore } from "@/stores/useAppStore";
import type { ProfileFetchMode, ProfileMeta } from "@/types/vanta";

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
  const [fetchMode, setFetchMode] = useState<ProfileFetchMode>("auto");
  const [userAgent, setUserAgent] = useState("");
  const [headersText, setHeadersText] = useState("");
  const { pending: saving, run } = useAsyncAction();
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!profile) return;
    setName(profile.name);
    setUrl(profile.url ?? "");
    setFetchMode(profile.fetchMode ?? "auto");
    const split = splitUserAgentHeader(profile.headers);
    setUserAgent(split.userAgent);
    setHeadersText(split.otherHeadersText);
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
        isRemote ? mergeUserAgentHeader(headersText, userAgent) : undefined,
        isRemote ? fetchMode : undefined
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
            {/* Not a <label>: it would name every radio after the group label
                instead of the option's own visible text. */}
            <div className="space-y-1.5">
              <span className="block text-xs font-medium text-fg-secondary">
                {t("profiles.fields.fetchMode")}
              </span>
              <SegmentedControl<ProfileFetchMode>
                value={fetchMode}
                disabled={saving}
                ariaLabel={t("profiles.fields.fetchModeAria")}
                options={[
                  { id: "auto", label: t("profiles.fields.fetchModes.auto") },
                  { id: "proxy", label: t("profiles.fields.fetchModes.proxy") },
                  { id: "direct", label: t("profiles.fields.fetchModes.direct") },
                ]}
                onChange={setFetchMode}
              />
            </div>
            <FormField label={t("profiles.fields.userAgent")} htmlFor="profile-meta-ua">
              <Input
                id="profile-meta-ua"
                value={userAgent}
                disabled={saving}
                onChange={(e) => setUserAgent(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && handleSave()}
                placeholder={t("profiles.fields.userAgentPlaceholder")}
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
