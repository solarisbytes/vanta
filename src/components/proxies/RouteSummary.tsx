import { Fragment } from "react";
import { Icon, LatencyValue, SectionLabel, TextButton } from "@/components/ui";
import { ChevronRight, Loader2 } from "lucide-react";
import { Trans, useTranslation } from "react-i18next";
import type { EffectiveRoute } from "@/lib/proxyGroupGraph";
import { cn } from "@/lib/cn";
import type { ProxyGroup, ProxyMode, ProxyNode } from "@/types/vanta";

/** Latency readout for the resolved leaf: spinner while testing, tone-colored value after. */
function RouteLatency({ node, timeoutLabel }: { node: ProxyNode; timeoutLabel: string }) {
  if (node.testing) {
    return <Icon icon={Loader2} className="animate-spin text-fg-muted" />;
  }
  return <LatencyValue delay={node.delay} timeoutLabel={timeoutLabel} className="text-xs" />;
}

export function RouteSummary({
  mode,
  route,
  groupsByName,
  nodes,
  coreRunning,
  labelFor = (name: string) => name,
  hiddenGroupNames,
  onJumpToGroup,
  onTestGroup,
}: {
  mode: ProxyMode;
  route: EffectiveRoute | null;
  groupsByName: ReadonlyMap<string, ProxyGroup>;
  nodes: Record<string, ProxyNode>;
  coreRunning: boolean;
  /** Friendly display name for a group (hides composer-generated suffixes). */
  labelFor?: (name: string) => string;
  /** Composer-synthesized buckets that have no standalone card to jump to. */
  hiddenGroupNames?: ReadonlySet<string>;
  onJumpToGroup?: (groupName: string) => void;
  onTestGroup?: (groupName: string) => void;
}) {
  const { t } = useTranslation();

  if (mode === "direct") {
    return (
      <div className="border-y border-line py-3 text-xs text-fg-secondary">
        <Trans
          i18nKey="proxies.directModeNotice"
          components={{ strong: <strong className="font-semibold text-fg" /> }}
        />
      </div>
    );
  }

  if (!coreRunning || !route) {
    return null;
  }

  const rootGroupName = route.path[0];
  const leafName = route.leaf;
  const leafNode = leafName ? nodes[leafName] : undefined;
  const label =
    mode === "global" ? t("proxies.summary.globalExit") : t("proxies.summary.defaultExit");

  return (
    <section
      aria-label={label}
      className="flex flex-wrap items-end justify-between gap-x-4 gap-y-2 border-b border-line pb-3.5"
    >
      <div className="min-w-0 flex-1 space-y-1">
        <SectionLabel as="span" className="block">
          {label}
        </SectionLabel>
        <div className="flex flex-wrap items-center gap-1.5 text-body">
          {route.path.length > 1 ? (
            route.path.map((segment, index) => {
              const isLeaf = index === route.path.length - 1;
              const isClickableGroup =
                !isLeaf &&
                groupsByName.has(segment) &&
                !(hiddenGroupNames?.has(segment) ?? false) &&
                Boolean(onJumpToGroup);
              return (
                <Fragment key={`${segment}-${index}`}>
                  {index > 0 && (
                    <Icon
                      icon={ChevronRight}
                      size="xs"
                      className="shrink-0 text-fg-muted"
                      aria-hidden="true"
                    />
                  )}
                  {isClickableGroup ? (
                    <TextButton tone="muted" onClick={() => onJumpToGroup?.(segment)}>
                      {labelFor(segment)}
                    </TextButton>
                  ) : (
                    <span
                      className={cn(
                        isLeaf
                          ? "text-title font-semibold tracking-tight text-fg"
                          : "text-fg-secondary"
                      )}
                    >
                      {isLeaf ? segment : labelFor(segment)}
                    </span>
                  )}
                </Fragment>
              );
            })
          ) : (
            <span className="text-fg-muted">{t("proxies.route.unselected")}</span>
          )}
        </div>
      </div>

      <div className="flex shrink-0 items-center gap-3 pb-0.5">
        {leafNode && <RouteLatency node={leafNode} timeoutLabel={t("proxies.actions.timeout")} />}
        {rootGroupName && onTestGroup && (
          <TextButton
            tone="muted"
            onClick={() => onTestGroup(rootGroupName)}
            title={t("proxies.group.testLatencyTitle")}
            className="text-caption"
          >
            {t("proxies.actions.testLatency")}
          </TextButton>
        )}
      </div>
    </section>
  );
}
