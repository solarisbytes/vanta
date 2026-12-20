import { useTranslation } from "react-i18next";
import { Switch } from "@/components/ui";
import { useAppStore } from "@/stores/useAppStore";

/**
 * The single system-proxy switch shared by the overview and settings page.
 * It reflects the observed OS state so every surface stays in sync.
 */
export function SystemProxySwitch() {
  const { t } = useTranslation();
  const systemProxy = useAppStore((s) => s.systemProxy);
  const toggleSystemProxy = useAppStore((s) => s.toggleSystemProxy);

  return (
    <Switch
      checked={systemProxy}
      onCheckedChange={(value) => void toggleSystemProxy(value)}
      label={t("settings.network.systemProxy.ariaLabel")}
    />
  );
}
