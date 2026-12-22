import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { CopyPlus } from "lucide-react";
import {
  Badge,
  Button,
  Icon,
  InlineAlert,
  Modal,
  ModalFooter,
  ModalHeader,
  Textarea,
} from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { cn } from "@/lib/cn";
import { getProfileYaml, isTauriRuntime } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { ProfileMeta } from "@/types/vanta";

export function ProfileYamlModal({
  profile,
  onClose,
}: {
  profile: ProfileMeta | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const updateProfileYaml = useAppStore((s) => s.updateProfileYaml);
  const cloneProfileToLocal = useAppStore((s) => s.cloneProfileToLocal);
  const [draft, setDraft] = useState("");
  const [loading, setLoading] = useState(false);
  const [loadFailed, setLoadFailed] = useState(false);
  const [retryKey, setRetryKey] = useState(0);
  const { pending: saving, run } = useAsyncAction();

  useEffect(() => {
    if (!profile) return;
    let active = true;
    setDraft(profile.yamlPreview);
    setLoadFailed(false);
    if (!isTauriRuntime()) {
      setLoading(false);
      return;
    }
    setLoading(true);
    void getProfileYaml(profile.id)
      .then((yaml) => {
        if (!active) return;
        if (yaml != null) {
          setDraft(yaml);
        } else {
          // Never leave the stale yamlPreview editable after a failed load.
          setDraft("");
          setLoadFailed(true);
        }
      })
      .catch(() => {
        if (!active) return;
        setDraft("");
        setLoadFailed(true);
      })
      .finally(() => {
        if (!active) return;
        setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [profile, retryKey]);

  if (!profile) return null;

  const isRemote = profile.type === "remote";
  const close = () => {
    if (!saving) onClose();
  };

  const handleSave = () => {
    if (loading || loadFailed) return;
    void run(async () => {
      const ok = await updateProfileYaml(profile.id, draft);
      if (ok) onClose();
    });
  };

  return (
    <Modal
      open
      onClose={close}
      ariaLabel={isRemote ? t("profiles.yaml.viewTitle") : t("profiles.yaml.editTitle")}
      className="flex w-full max-w-2xl flex-col overflow-hidden"
    >
      <ModalHeader
        title={
          isRemote
            ? t("profiles.yaml.viewTitleWithName", { name: profile.name })
            : t("profiles.yaml.editTitleWithName", { name: profile.name })
        }
        trailing={
          isRemote ? <Badge variant="neutral">{t("profiles.yaml.readOnly")}</Badge> : undefined
        }
        subtitle={isRemote ? t("profiles.yaml.readOnlyDescription") : undefined}
        onClose={onClose}
        closeDisabled={saving}
      />
      <div className="space-y-3 p-5">
        {loadFailed && (
          <InlineAlert
            variant="error"
            action={
              <Button
                size="sm"
                variant="secondary"
                disabled={loading || saving}
                onClick={() => setRetryKey((key) => key + 1)}
              >
                {t("policies.workspace.retry")}
              </Button>
            }
          >
            {t("profiles.errors.fileReadFailed")}
          </InlineAlert>
        )}
        <Textarea
          aria-label={t("profiles.fields.yamlContent")}
          value={draft}
          readOnly={isRemote}
          disabled={saving || loading || loadFailed}
          onChange={(e) => setDraft(e.target.value)}
          rows={14}
          spellCheck={false}
          mono
          className={cn("leading-relaxed", isRemote && "text-fg-secondary")}
        />
      </div>
      <ModalFooter className="justify-between">
        {isRemote ? (
          <>
            <div className="flex items-center gap-2">
              <Button
                variant="secondary"
                onClick={() => {
                  const id = profile.id;
                  onClose();
                  void cloneProfileToLocal(id);
                }}
              >
                <Icon icon={CopyPlus} />
                {t("profiles.actions.saveLocalCopy")}
              </Button>
            </div>
            <Button variant="primary" onClick={onClose}>
              {t("profiles.actions.close")}
            </Button>
          </>
        ) : (
          <div className="flex w-full justify-end gap-2">
            <Button variant="secondary" disabled={saving} onClick={onClose}>
              {t("profiles.actions.cancel")}
            </Button>
            <Button
              variant="primary"
              onClick={() => void handleSave()}
              disabled={saving || loading || loadFailed}
            >
              {saving ? t("profiles.yaml.validatingSave") : t("profiles.yaml.validateAndSave")}
            </Button>
          </div>
        )}
      </ModalFooter>
    </Modal>
  );
}
