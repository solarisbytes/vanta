import {
  Activity,
  ArrowRight,
  Check,
  ChevronDown,
  ChevronRight,
  Loader2,
  Pin,
  TriangleAlert,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { Badge, Button, Icon, LatencyValue, Num, TextButton } from "@/components/ui";
import { resolveEffectiveRoute } from "@/lib/proxyGroupGraph";
import { cn } from "@/lib/cn";
import { useAppStore } from "@/stores/useAppStore";
import type { ProxyGroup, ProxyNode } from "@/types/vanta";

export interface FilteredProxyGroup {
  name: string;
  type: string;
  now: string;
  filteredAll: string[];
  fixed?: string | null;
}

export interface GroupCardProps {
  group: FilteredProxyGroup;
  allGroupsByName: ReadonlyMap<string, ProxyGroup>;
  expanded: boolean;
  highlighted?: boolean;
  canJumpToSubgroup?: boolean;
  /** Friendly display name for a group (hides composer-generated suffixes). */
  labelFor?: (name: string) => string;
  /** Composer-synthesized buckets that are rendered inline instead of as cards. */
  hiddenGroupNames?: ReadonlySet<string>;
  /** Node names that have local health samples. */
  healthNodeNames?: ReadonlySet<string>;
  onToggleExpand: () => void;
  onJumpToGroup?: (groupName: string) => void;
  onOpenNodeHealth?: (node: string) => void;
  sectionRef?: (node: HTMLElement | null) => void;
}

interface GroupMemberRowProps {
  groupName: string;
  memberName: string;
  memberLabel: string;
  isSelected: boolean;
  isSelectableGroup: boolean;
  subgroup: ProxyGroup | undefined;
  subgroupLeaf: string | null;
  node: ProxyNode;
  canJumpToSubgroup: boolean;
  healthNodeNames?: ReadonlySet<string>;
  onSelect: () => void;
  onJumpToGroup?: (groupName: string) => void;
  onOpenNodeHealth?: (node: string) => void;
  onTestNode: () => void;
}

export function isAutoGroupType(groupType: string): boolean {
  return groupType === "URLTest" || groupType === "Fallback" || groupType === "LoadBalance";
}

export function isPinFailed(group: Pick<FilteredProxyGroup, "type" | "now" | "fixed">): boolean {
  if (group.type !== "URLTest") return false;
  const fixedName = group.fixed?.trim() ?? "";
  return fixedName.length > 0 && group.now !== fixedName;
}

function memberRowHighlightClass(isSelected: boolean, isSelectableGroup: boolean): string {
  if (isSelected) return "bg-subtle";
  if (isSelectableGroup) return "hover:bg-subtle/50";
  return "";
}

function GroupMemberRow({
  memberName,
  memberLabel: memberText,
  isSelected,
  isSelectableGroup,
  subgroup,
  subgroupLeaf,
  node,
  canJumpToSubgroup,
  healthNodeNames,
  onSelect,
  onJumpToGroup,
  onOpenNodeHealth,
  onTestNode,
}: GroupMemberRowProps) {
  const { t } = useTranslation();
  const isGroupMember = Boolean(subgroup);
  const memberLabel = (
    <>
      <Icon icon={Check} className={isSelected ? "text-accent" : "text-transparent"} />
      <span
        className={cn(
          "truncate text-body",
          isSelected ? "font-medium text-fg" : "text-fg-secondary"
        )}
      >
        {memberText}
      </span>
      {isGroupMember && subgroupLeaf && (
        <span className="truncate text-caption text-fg-muted">→ {subgroupLeaf}</span>
      )}
    </>
  );

  return (
    <div
      className={cn(
        "flex items-center gap-3 px-2 py-1.5 transition-colors",
        memberRowHighlightClass(isSelected, isSelectableGroup)
      )}
    >
      {isSelectableGroup ? (
        <TextButton
          aria-pressed={isSelected}
          aria-label={
            isGroupMember
              ? t("proxies.nested.selectGroupAria", { name: memberName })
              : t("proxies.member.selectNodeAria", { name: memberName })
          }
          onClick={onSelect}
          className="flex min-w-0 flex-1 items-center gap-2"
        >
          {memberLabel}
        </TextButton>
      ) : (
        <div
          aria-current={isSelected ? "true" : undefined}
          className="flex min-w-0 flex-1 items-center gap-2 text-left"
        >
          {memberLabel}
        </div>
      )}

      {subgroup ? (
        <>
          <Num className="hidden shrink-0 text-caption text-fg-muted sm:inline">
            {t("proxies.group.kind", { type: subgroup.type })}
          </Num>
          {canJumpToSubgroup && onJumpToGroup && (
            <Button
              size="icon-xs"
              variant="ghost"
              aria-label={t("proxies.group.jumpToGroupAria", { name: memberName })}
              title={t("proxies.group.jumpToGroupTitle")}
              className="shrink-0 text-fg-muted"
              onClick={() => onJumpToGroup(memberName)}
            >
              <Icon icon={ArrowRight} />
            </Button>
          )}
        </>
      ) : (
        <>
          <Num className="hidden shrink-0 text-caption text-fg-muted sm:inline">{node.type}</Num>
          {node.udp && <span className="shrink-0 text-caption text-fg-muted">UDP</span>}
          {onOpenNodeHealth && healthNodeNames?.has(memberName) && (
            <Button
              size="icon-xs"
              variant="ghost"
              aria-label={t("proxies.nodeHealth.openNodeAria", { name: memberName })}
              title={t("proxies.nodeHealth.openNodeAria", { name: memberName })}
              className="shrink-0 text-fg-muted"
              onClick={() => onOpenNodeHealth(memberName)}
            >
              <Icon icon={Activity} />
            </Button>
          )}
          <TextButton
            aria-label={t("proxies.member.testNodeAria", { name: memberName })}
            onClick={onTestNode}
            title={t("proxies.member.testNodeTitle")}
            className="w-14 shrink-0 justify-end text-right"
          >
            {node.testing ? (
              <Icon icon={Loader2} size="xs" className="ml-auto animate-spin text-fg-muted" />
            ) : (
              <LatencyValue
                delay={node.delay}
                timeoutLabel={t("proxies.actions.timeout")}
                pendingLabel={t("proxies.actions.testLatency")}
                className="text-caption"
              />
            )}
          </TextButton>
        </>
      )}
    </div>
  );
}

export function GroupCard({
  group,
  allGroupsByName,
  expanded,
  highlighted = false,
  canJumpToSubgroup = true,
  labelFor = (name: string) => name,
  hiddenGroupNames,
  healthNodeNames,
  onToggleExpand,
  onJumpToGroup,
  onOpenNodeHealth,
  sectionRef,
}: GroupCardProps) {
  const { t } = useTranslation();
  const nodes = useAppStore((s) => s.nodes);
  const selectProxy = useAppStore((s) => s.selectProxy);
  const unfixProxyGroup = useAppStore((s) => s.unfixProxyGroup);
  const testNodeDelay = useAppStore((s) => s.testNodeDelay);
  const pinnedTrayGroups = useAppStore((s) => s.pinnedTrayGroups);
  const groups = useAppStore((s) => s.groups);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const pushToast = useAppStore((s) => s.pushToast);

  const isSelectableGroup = group.type === "Selector";
  const isPinned = pinnedTrayGroups.includes(group.name);
  const primarySelectorName = groups.find((item) => item.type === "Selector")?.name;
  // The first Selector group is always shown as the tray's primary entry, so
  // pinning it would consume one of the three slots without changing the menu.
  const isPrimarySelector = isSelectableGroup && group.name === primarySelectorName;
  const pinFailed = isPinFailed(group);
  const fixedName = group.fixed?.trim() ?? "";

  const handleTogglePin = () => {
    if (isPrimarySelector && !isPinned) return;
    if (isPinned) {
      void updateSettings({
        pinnedTrayGroups: pinnedTrayGroups.filter((name) => name !== group.name),
      });
      return;
    }
    if (pinnedTrayGroups.length >= 3) {
      pushToast({
        title: t("proxies.group.pinTrayLimit"),
        variant: "warning",
      });
      return;
    }
    void updateSettings({
      pinnedTrayGroups: [...pinnedTrayGroups, group.name],
    });
  };

  const currentNow = group.now?.trim() ?? "";
  const nowIsSubgroup = currentNow.length > 0 && allGroupsByName.has(currentNow);
  const resolvedLeaf =
    currentNow.length > 0
      ? (resolveEffectiveRoute(group.name, allGroupsByName)?.leaf ?? currentNow)
      : null;

  const headerLeafNode = resolvedLeaf ? nodes[resolvedLeaf] : undefined;
  return (
    <section
      ref={sectionRef}
      data-group-name={group.name}
      className={cn("scroll-mt-4 transition-colors", highlighted && "bg-accent-soft/20")}
    >
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5 px-1 py-2.5">
        <TextButton
          aria-expanded={expanded}
          onClick={onToggleExpand}
          className="flex min-w-0 flex-1 items-center gap-2"
        >
          {expanded ? (
            <Icon icon={ChevronDown} className="shrink-0 text-fg-muted" />
          ) : (
            <Icon icon={ChevronRight} className="shrink-0 text-fg-muted" />
          )}
          <h2 className="truncate text-body font-semibold text-fg">{labelFor(group.name)}</h2>
          <span className="shrink-0 text-caption text-fg-muted">{group.type}</span>
          {pinFailed && (
            <Badge variant="danger" className="shrink-0 gap-1">
              <Icon icon={TriangleAlert} size="xs" aria-hidden="true" />
              {t("proxies.urlTest.pinFailed")}
            </Badge>
          )}
          {currentNow && (
            <span className="min-w-0 truncate text-caption text-fg-secondary">
              {nowIsSubgroup && resolvedLeaf && resolvedLeaf !== currentNow
                ? t("proxies.group.currentThrough", {
                    selected: labelFor(currentNow),
                    leaf: resolvedLeaf,
                  })
                : t("proxies.group.currentLeaf", { leaf: resolvedLeaf ?? currentNow })}
            </span>
          )}
        </TextButton>

        <div className="flex shrink-0 items-center gap-3 text-caption text-fg-muted">
          {headerLeafNode && (
            <LatencyValue
              delay={headerLeafNode.delay}
              timeoutLabel={t("proxies.actions.timeout")}
              className="text-caption"
            />
          )}
          <Num>{t("proxies.group.nodeCount", { count: group.filteredAll.length })}</Num>
          {fixedName.length > 0 && (
            <TextButton
              tone="accent"
              onClick={() => void unfixProxyGroup(group.name)}
              className="text-caption"
            >
              {t("proxies.group.unfix")}
            </TextButton>
          )}
          <TextButton
            tone="muted"
            onClick={() => useAppStore.getState().testGroupDelay(group.name)}
            title={t("proxies.group.testLatencyTitle")}
            className="text-caption"
          >
            {t("proxies.actions.testLatency")}
          </TextButton>
          {isSelectableGroup && (!isPrimarySelector || isPinned) && (
            <Button
              size="icon-xs"
              variant="ghost"
              aria-pressed={isPinned}
              aria-label={isPinned ? t("proxies.group.unpinTray") : t("proxies.group.pinTray")}
              title={isPinned ? t("proxies.group.unpinTray") : t("proxies.group.pinTray")}
              className={cn("shrink-0", isPinned ? "text-accent" : "text-fg-muted")}
              onClick={handleTogglePin}
            >
              <Icon icon={Pin} />
            </Button>
          )}
        </div>
      </div>

      {pinFailed && (
        <div className="ml-6 border-t border-line/60 py-1.5 text-caption text-danger">
          {t("proxies.urlTest.pinFailedDescription", {
            fixed: fixedName,
            current: group.now,
          })}
        </div>
      )}

      {expanded && (
        <div className="ml-5 divide-y divide-line/50 border-t border-line/60 pb-1">
          {group.filteredAll.map((memberName) => {
            const subgroup = allGroupsByName.get(memberName);
            const subgroupLeaf = subgroup
              ? (resolveEffectiveRoute(subgroup.name, allGroupsByName)?.leaf ??
                subgroup.now?.trim() ??
                null)
              : null;
            const node = nodes[memberName] ?? {
              name: memberName,
              type: subgroup?.type ?? "Selector",
              udp: false,
              delay: null,
            };

            return (
              <GroupMemberRow
                key={memberName}
                groupName={group.name}
                memberName={memberName}
                memberLabel={labelFor(memberName)}
                isSelected={group.now === memberName}
                isSelectableGroup={isSelectableGroup}
                subgroup={subgroup}
                subgroupLeaf={subgroupLeaf}
                node={node}
                canJumpToSubgroup={
                  canJumpToSubgroup && !(hiddenGroupNames?.has(memberName) ?? false)
                }
                healthNodeNames={healthNodeNames}
                onSelect={() => selectProxy(group.name, memberName)}
                onJumpToGroup={onJumpToGroup}
                onOpenNodeHealth={onOpenNodeHealth}
                onTestNode={() => testNodeDelay(memberName)}
              />
            );
          })}
        </div>
      )}
    </section>
  );
}
