import { useTranslation } from "react-i18next";
import { AlertCircle, AlertTriangle, CheckCircle2, Info, X, type LucideIcon } from "lucide-react";
import { cn } from "@/lib/cn";
import { Button } from "./Button";
import { Icon } from "./Icon";
import { useAppStore } from "@/stores/useAppStore";
import type { ToastItem } from "@/types/vanta";

type ToastVariant = NonNullable<ToastItem["variant"]>;

const TOAST_ICON: Record<ToastVariant, LucideIcon> = {
  default: Info,
  success: CheckCircle2,
  warning: AlertTriangle,
  error: AlertCircle,
};

const TOAST_ICON_COLOR: Record<ToastVariant, string> = {
  default: "text-accent",
  success: "text-success",
  warning: "text-warning",
  error: "text-danger",
};

export function ToastViewport() {
  const { t } = useTranslation();
  const toasts = useAppStore((s) => s.toasts);
  const dismissToast = useAppStore((s) => s.dismissToast);

  if (toasts.length === 0) return null;

  return (
    <div
      role="status"
      aria-live="polite"
      className="pointer-events-none fixed right-4 bottom-4 z-[200] flex w-80 flex-col gap-2"
    >
      {toasts.map((toast) => {
        const variant = toast.variant ?? "default";

        return (
          <div
            key={toast.id}
            className="popover-surface pointer-events-auto flex items-start gap-2.5 p-3 shadow-xl"
          >
            <Icon
              icon={TOAST_ICON[variant]}
              size="md"
              className={cn("mt-0.5", TOAST_ICON_COLOR[variant])}
            />
            <div className="min-w-0 flex-1">
              <div className="text-body font-medium text-fg">{toast.title}</div>
              {toast.description && (
                <div className="mt-0.5 text-xs break-words whitespace-pre-line text-fg-secondary">
                  {toast.description}
                </div>
              )}
            </div>
            <Button
              size="icon-xs"
              variant="ghost"
              aria-label={t("ui.dismissToast")}
              onClick={() => dismissToast(toast.id)}
              className="-mt-1 -mr-1 rounded p-0.5 text-fg-muted"
            >
              <Icon icon={X} />
            </Button>
          </div>
        );
      })}
    </div>
  );
}
