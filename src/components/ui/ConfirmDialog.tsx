import { useTranslation } from "react-i18next";
import { AlertTriangle } from "lucide-react";
import { Button } from "./Button";
import { Icon } from "./Icon";
import { InlineAlert } from "./InlineAlert";
import { Modal } from "./Modal";

export function ConfirmDialog({
  open,
  title,
  description,
  confirmText,
  cancelText,
  loading = false,
  error,
  onConfirm,
  onCancel,
}: {
  open: boolean;
  title: string;
  description?: string;
  confirmText?: string;
  cancelText?: string;
  loading?: boolean;
  error?: string | null;
  onConfirm: () => void | Promise<void>;
  onCancel: () => void;
}) {
  const { t } = useTranslation();

  return (
    <Modal
      open={open}
      onClose={() => {
        if (!loading) onCancel();
      }}
      ariaLabel={title}
      className="w-full max-w-sm overflow-hidden"
    >
      <div className="flex items-start gap-3 p-5">
        <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-danger-soft text-danger">
          <Icon icon={AlertTriangle} size="md" />
        </div>
        <div className="min-w-0 flex-1">
          <h3 className="text-title font-semibold text-fg">{title}</h3>
          {description && (
            <p className="mt-1 text-body leading-relaxed text-fg-secondary">{description}</p>
          )}
        </div>
      </div>
      {error && (
        <div className="px-5 pb-3">
          <InlineAlert variant="error">{error}</InlineAlert>
        </div>
      )}
      <div className="flex justify-end gap-2 border-t border-line bg-subtle/40 px-5 py-3">
        <Button variant="secondary" disabled={loading} onClick={onCancel}>
          {cancelText ?? t("ui.cancel")}
        </Button>
        <Button variant="destructive" disabled={loading} onClick={() => void onConfirm()}>
          {loading ? t("ui.processing") : (confirmText ?? t("ui.confirm"))}
        </Button>
      </div>
    </Modal>
  );
}
