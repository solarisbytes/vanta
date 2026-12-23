import { useTranslation } from "react-i18next";
import {
  Badge,
  DrawerSection,
  DrawerSections,
  ListGroup,
  ListRow,
  RightDrawer,
} from "@/components/ui";

export interface ModeGuideDrawerProps {
  open: boolean;
  onClose: () => void;
}

function GuideRow({
  title,
  badge,
  description,
}: {
  title: string;
  badge?: string;
  description: string;
}) {
  return (
    <ListRow className="items-start py-3">
      <div className="min-w-0 space-y-1">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-body font-medium text-fg">{title}</span>
          {badge && <Badge variant="accent">{badge}</Badge>}
        </div>
        <p className="text-xs leading-relaxed text-fg-secondary">{description}</p>
      </div>
    </ListRow>
  );
}

export function ModeGuideDrawer({ open, onClose }: ModeGuideDrawerProps) {
  const { t } = useTranslation();

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("modeGuide.title")}
      closeLabel={t("modeGuide.closeLabel")}
      className="max-w-lg"
    >
      <DrawerSections>
        <DrawerSection
          title={t("modeGuide.proxyModes.title")}
          description={t("modeGuide.proxyModes.description")}
        >
          <ListGroup>
            <GuideRow
              title={t("dashboard.proxyModes.rule")}
              badge={t("modeGuide.recommended")}
              description={t("modeGuide.proxyModes.rule")}
            />
            <GuideRow
              title={t("dashboard.proxyModes.global")}
              description={t("modeGuide.proxyModes.global")}
            />
            <GuideRow
              title={t("dashboard.proxyModes.direct")}
              description={t("modeGuide.proxyModes.direct")}
            />
          </ListGroup>
        </DrawerSection>

        <DrawerSection
          title={t("modeGuide.takeover.title")}
          description={t("modeGuide.takeover.description")}
        >
          <ListGroup>
            <GuideRow
              title={t("dashboard.controls.systemProxy.label")}
              badge={t("modeGuide.recommended")}
              description={t("modeGuide.takeover.systemProxy")}
            />
            <GuideRow
              title={t("modeGuide.takeover.tunTitle")}
              description={t("modeGuide.takeover.tun")}
            />
          </ListGroup>
        </DrawerSection>

        <DrawerSection
          title={t("modeGuide.profilesPolicies.title")}
          description={t("modeGuide.profilesPolicies.description")}
        >
          <ListGroup>
            <GuideRow
              title={t("modeGuide.profilesPolicies.profileTitle")}
              description={t("modeGuide.profilesPolicies.profile")}
            />
            <GuideRow
              title={t("modeGuide.profilesPolicies.policyTitle")}
              description={t("modeGuide.profilesPolicies.policy")}
            />
          </ListGroup>
        </DrawerSection>
      </DrawerSections>
    </RightDrawer>
  );
}
