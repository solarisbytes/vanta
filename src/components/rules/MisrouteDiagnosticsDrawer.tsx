import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  DrawerSection,
  DrawerSections,
  EmptyState,
  InlineAlert,
  ListGroup,
  ListRow,
  Num,
  RightDrawer,
} from "@/components/ui";
import type { MisrouteFinding, MisrouteKind } from "@/lib/misrouteHeuristics";
import type { Policy } from "@/types/vanta";

export interface MisrouteDiagnosticsDrawerProps {
  open: boolean;
  findings: readonly MisrouteFinding[];
  policies?: readonly Policy[];
  coreRunning: boolean;
  onAddDirectRule: (finding: MisrouteFinding) => void;
  onOpenPolicy?: (policyId: string) => void;
  onDiagnoseHost: (host: string) => void;
  onOpenTemplates: () => void;
  onClose: () => void;
}

const KIND_BADGE_CONFIG: Record<
  MisrouteKind,
  {
    variant: "warning" | "neutral";
    labelKey:
      | "rules.misroute.kinds.domesticViaMatch"
      | "rules.misroute.kinds.privateViaProxy"
      | "rules.misroute.kinds.domesticViaProxy";
  }
> = {
  "domestic-via-match": {
    variant: "warning",
    labelKey: "rules.misroute.kinds.domesticViaMatch",
  },
  "private-via-proxy": {
    variant: "warning",
    labelKey: "rules.misroute.kinds.privateViaProxy",
  },
  "domestic-via-proxy": {
    variant: "neutral",
    labelKey: "rules.misroute.kinds.domesticViaProxy",
  },
};

export function MisrouteDiagnosticsDrawer({
  open,
  findings,
  policies = [],
  coreRunning,
  onAddDirectRule,
  onOpenPolicy,
  onDiagnoseHost,
  onOpenTemplates,
  onClose,
}: MisrouteDiagnosticsDrawerProps) {
  const { t } = useTranslation();

  const policyNameById = useMemo(() => {
    const map = new Map<string, string>();
    for (const policy of policies) {
      map.set(policy.id, policy.name.trim() || policy.id);
    }
    return map;
  }, [policies]);

  function renderPrimaryAction(finding: MisrouteFinding, shadowedPolicyId: string | null) {
    if (finding.alreadyCoveredInDraft) {
      return <Badge variant="neutral">{t("rules.misroute.alreadyCovered")}</Badge>;
    }
    if (shadowedPolicyId) {
      return (
        <Button size="xs" variant="secondary" onClick={() => onOpenPolicy?.(shadowedPolicyId)}>
          {t("rules.misroute.editPolicy")}
        </Button>
      );
    }
    return (
      <Button size="xs" variant="secondary" onClick={() => onAddDirectRule(finding)}>
        {t("rules.misroute.addDirect")}
      </Button>
    );
  }

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("rules.misroute.title")}
      subtitle={t("rules.misroute.subtitle")}
      closeLabel={t("rules.misroute.closeLabel")}
      className="max-w-xl"
      footer={
        <Button size="sm" variant="secondary" onClick={onClose}>
          {t("ui.close")}
        </Button>
      }
    >
      <DrawerSections>
        <InlineAlert variant="info">{t("rules.misroute.localOnlyNotice")}</InlineAlert>

        {findings.length === 0 ? (
          <EmptyState
            action={
              <Button size="sm" variant="secondary" onClick={onOpenTemplates}>
                {t("rules.misroute.openTemplates")}
              </Button>
            }
          >
            <p className="text-body font-medium text-fg">
              {coreRunning ? t("rules.misroute.emptyTitle") : t("rules.misroute.coreStoppedTitle")}
            </p>
            <p className="mt-1 text-caption text-fg-muted">
              {coreRunning ? t("rules.misroute.emptyDesc") : t("rules.misroute.coreStoppedDesc")}
            </p>
          </EmptyState>
        ) : (
          <DrawerSection
            title={t("rules.misroute.findingsTitle")}
            badge={
              <Badge variant="neutral" mono>
                {findings.length}
              </Badge>
            }
          >
            <ListGroup>
              {findings.map((finding) => {
                const badgeConfig = KIND_BADGE_CONFIG[finding.kind];
                const showSampleHost =
                  Boolean(finding.sampleHost) && finding.sampleHost !== finding.rootHost;
                const shadowedPolicyId = !finding.alreadyCoveredInDraft
                  ? (finding.shadowedByPolicyId ?? null)
                  : null;
                const shadowedPolicyName = shadowedPolicyId
                  ? (policyNameById.get(shadowedPolicyId) ?? shadowedPolicyId)
                  : null;

                return (
                  <ListRow key={finding.id} hoverable>
                    <div className="min-w-0 flex-1 space-y-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <Num className="truncate text-body font-medium text-fg">
                          {finding.rootHost}
                        </Num>
                        <Badge variant={badgeConfig.variant}>{t(badgeConfig.labelKey)}</Badge>
                        {shadowedPolicyName && (
                          <Badge variant="neutral">
                            {t("rules.misroute.shadowedByPolicy", { policy: shadowedPolicyName })}
                          </Badge>
                        )}
                      </div>
                      <div className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-caption text-fg-muted">
                        <Num className="text-fg-secondary">{finding.matchedRule}</Num>
                        <span aria-hidden="true">→</span>
                        <Num className="text-fg-secondary">{finding.egressChain}</Num>
                        <span aria-hidden="true">·</span>
                        <Num>
                          {t("rules.misroute.connectionCount", {
                            count: finding.connectionCount,
                          })}
                        </Num>
                        {showSampleHost && (
                          <>
                            <span aria-hidden="true">·</span>
                            <Num className="truncate">
                              {t("rules.misroute.sampleHost", { host: finding.sampleHost })}
                            </Num>
                          </>
                        )}
                      </div>
                    </div>

                    <div className="flex shrink-0 items-center gap-1.5">
                      {renderPrimaryAction(finding, shadowedPolicyId)}
                      <Button
                        size="xs"
                        variant="ghost"
                        onClick={() => onDiagnoseHost(finding.sampleHost || finding.rootHost)}
                      >
                        {t("rules.misroute.diagnose")}
                      </Button>
                    </div>
                  </ListRow>
                );
              })}
            </ListGroup>
          </DrawerSection>
        )}
      </DrawerSections>
    </RightDrawer>
  );
}
