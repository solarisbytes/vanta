import { useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Badge, Button, ConfirmDialog } from "@/components/ui";
import { useAppStore } from "@/stores/useAppStore";

/**
 * macOS privileged service status + install / reinstall / uninstall actions.
 * Shared by the Settings network section and the Dashboard overview.
 */
export function ServiceModeControl() {
  const { t } = useTranslation();
  const tunSupported = useAppStore((s) => s.tunSupported);
  const serviceInstalled = useAppStore((s) => s.serviceInstalled);
  const serviceRunning = useAppStore((s) => s.serviceRunning);
  const serviceCompatible = useAppStore((s) => s.serviceCompatible);
  const serviceCoreOutdated = useAppStore((s) => s.serviceCoreOutdated);
  const serviceBusy = useAppStore((s) => s.serviceBusy);
  const installService = useAppStore((s) => s.installService);
  const uninstallService = useAppStore((s) => s.uninstallService);
  const [confirmUninstall, setConfirmUninstall] = useState(false);

  const serviceOutdated = serviceInstalled && (!serviceCompatible || serviceCoreOutdated);
  let serviceBadgeVariant: "success" | "warning" | "neutral" = "neutral";
  let serviceStatusLabel = t("settings.network.service.statusNotInstalled");
  if (serviceOutdated) {
    serviceBadgeVariant = "warning";
    serviceStatusLabel = t("settings.network.service.statusOutdated");
  } else if (serviceRunning && serviceCompatible && !serviceCoreOutdated) {
    serviceBadgeVariant = "success";
    serviceStatusLabel = t("settings.network.service.statusRunning");
  } else if (serviceInstalled) {
    serviceStatusLabel = t("settings.network.service.statusInstalledNotRunning");
  }

  if (!tunSupported && !serviceInstalled && !serviceRunning) return null;

  let serviceAction: ReactNode;
  if (serviceOutdated) {
    serviceAction = (
      <Button
        size="sm"
        variant="secondary"
        disabled={serviceBusy}
        onClick={() => void installService()}
      >
        {serviceBusy
          ? t("settings.network.service.processing")
          : t("settings.network.service.reinstall")}
      </Button>
    );
  } else if (serviceInstalled || serviceRunning) {
    serviceAction = (
      <Button
        size="sm"
        variant="danger"
        disabled={serviceBusy}
        onClick={() => setConfirmUninstall(true)}
      >
        {serviceBusy
          ? t("settings.network.service.processing")
          : t("settings.network.service.uninstall")}
      </Button>
    );
  } else {
    serviceAction = (
      <Button
        size="sm"
        variant="secondary"
        disabled={serviceBusy}
        onClick={() => void installService()}
      >
        {serviceBusy
          ? t("settings.network.service.authorizing")
          : t("settings.network.service.install")}
      </Button>
    );
  }

  return (
    <>
      <div className="flex items-center justify-between gap-4 px-3 py-3">
        <div className="flex min-w-0 items-center gap-2">
          <span className="text-body font-medium text-fg">
            {t("settings.network.service.title")}
          </span>
          <Badge variant={serviceBadgeVariant}>{serviceStatusLabel}</Badge>
        </div>
        {serviceAction}
      </div>

      <ConfirmDialog
        open={confirmUninstall}
        title={t("settings.network.confirmUninstall.title")}
        description={t("settings.network.confirmUninstall.description")}
        confirmText={t("settings.network.confirmUninstall.confirm")}
        cancelText={t("settings.common.cancel")}
        loading={serviceBusy}
        onCancel={() => setConfirmUninstall(false)}
        onConfirm={async () => {
          await uninstallService();
          setConfirmUninstall(false);
        }}
      />
    </>
  );
}
