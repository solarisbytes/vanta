import { useState, type ReactNode } from "react";
import { Copy } from "lucide-react";
import { useTranslation } from "react-i18next";
import { ProxyToolkitDrawer } from "@/components/network/ProxyToolkitDrawer";
import { ModeGuideDrawer } from "@/components/onboarding/ModeGuideDrawer";
import {
  Button,
  Icon,
  ListGroup,
  ListRow,
  SectionLabel,
  SegmentedControl,
  Switch,
} from "@/components/ui";
import { SystemProxySwitch } from "@/components/systemProxy/SystemProxySwitch";
import { buildProxyEnvSnippet } from "@/lib/proxyEnvTemplates";
import { PROXY_MODE_OPTIONS } from "@/lib/proxyModes";
import { showErrorToast } from "@/lib/toast";
import { useAppStore } from "@/stores/useAppStore";
import { MihomoCoreControl } from "./MihomoCoreControl";
import { ServiceModeControl } from "./ServiceModeControl";

const PROXY_MODE_LABEL_KEYS = {
  rule: "dashboard.proxyModes.rule",
  global: "dashboard.proxyModes.global",
  direct: "dashboard.proxyModes.direct",
} as const;

function ControlRow({
  label,
  hint,
  children,
}: {
  label: string;
  hint?: string;
  children: ReactNode;
}) {
  return (
    <ListRow className="py-3">
      <div className="min-w-0">
        <div className="text-body font-medium text-fg">{label}</div>
        {hint && <div className="mt-0.5 text-caption text-fg-secondary">{hint}</div>}
      </div>
      <div className="flex shrink-0 items-center gap-2">{children}</div>
    </ListRow>
  );
}

export function DashboardControls() {
  const { t } = useTranslation();
  const mode = useAppStore((s) => s.mode);
  const setMode = useAppStore((s) => s.setMode);
  const tunEnabled = useAppStore((s) => s.tunEnabled);
  const toggleTun = useAppStore((s) => s.toggleTun);
  const serviceBusy = useAppStore((s) => s.serviceBusy);
  const serviceInstalled = useAppStore((s) => s.serviceInstalled);
  const mixedPort = useAppStore((s) => s.mixedPort);
  const pushToast = useAppStore((s) => s.pushToast);
  const [toolkitOpen, setToolkitOpen] = useState(false);
  const [modeGuideOpen, setModeGuideOpen] = useState(false);

  const handleQuickCopyEnv = async () => {
    try {
      await navigator.clipboard.writeText(buildProxyEnvSnippet("sh", "127.0.0.1", mixedPort));
      pushToast({ title: t("toolkit.copied"), variant: "success" });
    } catch (err) {
      showErrorToast(pushToast, t("toolkit.copyFailed"), err);
    }
  };
  const proxyModeOptions = PROXY_MODE_OPTIONS.map((option) => ({
    ...option,
    label: t(PROXY_MODE_LABEL_KEYS[option.id]),
  }));

  return (
    <section aria-label={t("dashboard.controls.section")}>
      <div className="flex items-center justify-between gap-3">
        <SectionLabel>{t("dashboard.controls.section")}</SectionLabel>
        <Button size="xs" variant="ghost" onClick={() => setModeGuideOpen(true)}>
          {t("modeGuide.trigger")}
        </Button>
      </div>

      <ListGroup className="mt-2">
        <ControlRow label={t("dashboard.controls.proxyMode.label")}>
          <SegmentedControl
            value={mode}
            options={proxyModeOptions}
            onChange={(m) => void setMode(m)}
            ariaLabel={t("dashboard.controls.proxyMode.label")}
          />
        </ControlRow>

        <ControlRow label={t("dashboard.controls.systemProxy.label")}>
          <SystemProxySwitch />
        </ControlRow>

        <ControlRow
          label={t("dashboard.controls.tun.label")}
          hint={
            serviceBusy
              ? t("dashboard.controls.tun.waitingAuth")
              : !serviceInstalled && !tunEnabled
                ? t("dashboard.controls.tun.installService")
                : undefined
          }
        >
          <Switch
            checked={tunEnabled}
            disabled={serviceBusy}
            onCheckedChange={(v) => void toggleTun(v)}
            label={t("dashboard.controls.tun.toggleLabel")}
          />
        </ControlRow>

        <ServiceModeControl />

        <MihomoCoreControl />

        <ControlRow label={t("toolkit.dashboardRow.label")}>
          <Button size="sm" variant="ghost" onClick={() => void handleQuickCopyEnv()}>
            <Icon icon={Copy} />
            {t("toolkit.dashboardRow.quickCopy")}
          </Button>
          <Button size="sm" variant="secondary" onClick={() => setToolkitOpen(true)}>
            {t("toolkit.dashboardRow.open")}
          </Button>
        </ControlRow>
      </ListGroup>
      <ProxyToolkitDrawer open={toolkitOpen} onClose={() => setToolkitOpen(false)} />
      <ModeGuideDrawer open={modeGuideOpen} onClose={() => setModeGuideOpen(false)} />
    </section>
  );
}
