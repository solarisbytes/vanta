import { Pin, TriangleAlert, Zap } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  DrawerSection,
  DrawerSections,
  Icon,
  ListGroup,
  ListRow,
  Num,
  RightDrawer,
  SegmentedControl,
  TextButton,
} from "@/components/ui";
import { TargetDiagnosticsPanel } from "@/components/diagnostics/TargetDiagnosticsDrawer";
import type { ProxyGroup } from "@/types/vanta";
import { isAutoGroupType, isPinFailed } from "./GroupCard";

export function DiagnosticsDrawer({
  open,
  onClose,
  orphanGroups,
  ruleCountByGroup,
  autoGroups,
  onJumpToGroup,
  tab,
  onTabChange,
}: {
  open: boolean;
  onClose: () => void;
  orphanGroups: ProxyGroup[];
  ruleCountByGroup: Record<string, number>;
  autoGroups: ProxyGroup[];
  onJumpToGroup?: (groupName: string) => void;
  tab: "target" | "route";
  onTabChange: (tab: "target" | "route") => void;
}) {
  const { t } = useTranslation();

  const ruleEntries = Object.entries(ruleCountByGroup).sort((a, b) => b[1] - a[1]);

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("proxies.diagnostics.title")}
      subtitle={t("proxies.diagnostics.subtitle")}
      closeLabel={t("proxies.diagnostics.closeLabel")}
    >
      <div className="space-y-4">
        <SegmentedControl
          value={tab}
          ariaLabel={t("proxies.diagnostics.title")}
          options={[
            { id: "target", label: t("proxies.diagnostics.targetTab") },
            { id: "route", label: t("proxies.diagnostics.routeTab") },
          ]}
          onChange={(next) => onTabChange(next as "target" | "route")}
        />
        {tab === "target" ? (
          <TargetDiagnosticsPanel open={open && tab === "target"} />
        ) : (
          <DrawerSections>
            <DrawerSection
              title={t("proxies.orphans.title")}
              badge={
                <Badge variant={orphanGroups.length > 0 ? "warning" : "neutral"}>
                  {orphanGroups.length}
                </Badge>
              }
            >
              {orphanGroups.length === 0 ? (
                <p className="text-xs text-fg-muted">{t("proxies.diagnostics.noOrphans")}</p>
              ) : (
                <>
                  <p className="text-caption text-fg-muted">{t("proxies.orphans.description")}</p>
                  <ListGroup>
                    {orphanGroups.map((group) => (
                      <ListRow key={group.name} className="min-h-0 gap-3 py-2">
                        <div className="min-w-0">
                          <div className="flex items-center gap-2">
                            <span className="truncate text-xs font-medium text-fg">
                              {group.name}
                            </span>
                            <span className="shrink-0 text-caption text-fg-muted">
                              {group.type}
                            </span>
                          </div>
                          <div className="mt-0.5 truncate text-caption text-fg-muted">
                            {t("proxies.orphans.current", { current: group.now || "—" })}
                          </div>
                        </div>
                        <Badge variant="warning" className="shrink-0">
                          {t("proxies.orphans.badge")}
                        </Badge>
                      </ListRow>
                    ))}
                  </ListGroup>
                </>
              )}
            </DrawerSection>

            <DrawerSection
              title={t("proxies.diagnostics.ruleDistributionTitle")}
              badge={<Badge variant="neutral">{ruleEntries.length}</Badge>}
            >
              {ruleEntries.length === 0 ? (
                <p className="text-xs text-fg-muted">
                  {t("proxies.diagnostics.noRuleDistribution")}
                </p>
              ) : (
                <ListGroup>
                  {ruleEntries.map(([groupName, count]) => (
                    <ListRow key={groupName} className="min-h-0 gap-3 py-2">
                      {onJumpToGroup ? (
                        <TextButton
                          onClick={() => {
                            onClose();
                            onJumpToGroup(groupName);
                          }}
                          className="min-w-0 flex-1 truncate text-xs font-medium text-fg hover:text-accent"
                        >
                          {groupName}
                        </TextButton>
                      ) : (
                        <span className="min-w-0 flex-1 truncate text-xs font-medium text-fg">
                          {groupName}
                        </span>
                      )}
                      <Num className="shrink-0 text-caption text-fg-muted">
                        {t("proxies.group.ruleCount", { count })}
                      </Num>
                    </ListRow>
                  ))}
                </ListGroup>
              )}
            </DrawerSection>

            <DrawerSection
              title={t("proxies.diagnostics.autoGroupsTitle")}
              badge={<Badge variant="neutral">{autoGroups.length}</Badge>}
            >
              {autoGroups.length === 0 ? (
                <p className="text-xs text-fg-muted">{t("proxies.diagnostics.noAutoGroups")}</p>
              ) : (
                <ListGroup>
                  {autoGroups
                    .filter((group) => isAutoGroupType(group.type))
                    .map((group) => {
                      const fixedName = group.fixed?.trim() ?? "";
                      const isPinned = fixedName.length > 0;
                      const pinFailed = isPinFailed(group);

                      let variant: "neutral" | "warning" | "danger" = "neutral";
                      let icon = <Icon icon={Zap} size="xs" aria-hidden="true" />;
                      let statusLabel = t("proxies.urlTest.autoSelect");
                      let description = t("proxies.urlTest.autoSelectDescription");

                      if (pinFailed) {
                        variant = "danger";
                        icon = <Icon icon={TriangleAlert} size="xs" aria-hidden="true" />;
                        statusLabel = t("proxies.urlTest.pinFailed");
                        description = t("proxies.urlTest.pinFailedDescription", {
                          fixed: fixedName,
                          current: group.now,
                        });
                      } else if (isPinned) {
                        variant = "warning";
                        icon = <Icon icon={Pin} size="xs" aria-hidden="true" />;
                        statusLabel = t("proxies.urlTest.pinned");
                        description = t("proxies.urlTest.pinnedDescription", { fixed: fixedName });
                      }

                      return (
                        <ListRow
                          key={group.name}
                          className="min-h-0 flex-col items-start gap-1 py-2.5"
                        >
                          <div className="flex w-full items-center justify-between gap-2">
                            <div className="flex min-w-0 items-center gap-2">
                              <span className="truncate text-xs font-medium text-fg">
                                {group.name}
                              </span>
                              <span className="shrink-0 text-caption text-fg-muted">
                                {group.type}
                              </span>
                            </div>
                            <Badge variant={variant} className="shrink-0 gap-1">
                              {icon}
                              {statusLabel}
                            </Badge>
                          </div>
                          <p className="text-caption text-fg-muted">{description}</p>
                        </ListRow>
                      );
                    })}
                </ListGroup>
              )}
            </DrawerSection>
          </DrawerSections>
        )}
      </div>
    </RightDrawer>
  );
}
