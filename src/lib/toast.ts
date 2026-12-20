import type { ToastItem } from "@/types/vanta";

type PushToast = (toast: Omit<ToastItem, "id">) => void;

export function showErrorToast(pushToast: PushToast, title: string, error: unknown) {
  pushToast({
    title,
    description: String(error),
    variant: "error",
  });
}
