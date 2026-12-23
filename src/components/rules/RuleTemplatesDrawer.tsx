import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  DrawerSection,
  DrawerSections,
  InlineAlert,
  ListGroup,
  ListRow,
  Num,
  RightDrawer,
} from "@/components/ui";
import {
  planRuleTemplateApplication,
  RULE_TEMPLATES,
  type RuleTemplateSpec,
} from "@/lib/ruleTemplates";
import { resolveCompiledTargetName } from "@/lib/ruleRuntime";
import type { Policy, PolicyTopology, Rule, TargetRef } from "@/types/vanta";
import { RuleTargetSelect } from "./RuleTargetSelect";

export interface RuleTemplatesDrawerProps {
  open: boolean;
  draftRules: readonly Rule[];
  topology: PolicyTopology | null;
  policies: readonly Policy[];
  onApplyRules: (rules: Rule[]) => void;
  onClose: () => void;
}

function defaultProxyTarget(topology: PolicyTopology | null): TargetRef | null {
  if (topology?.mainGroup?.trim()) {
    return { kind: "mainGroup" };
  }
  const firstSource = topology?.sources[0];
  if (firstSource?.exitGroup?.trim()) {
    return { kind: "profileDefault", profileId: firstSource.profileId };
  }
  return null;
}

const DIRECT_TEMPLATES: readonly RuleTemplateSpec[] = RULE_TEMPLATES.filter(
  (spec) => spec.category === "direct"
);
const PROXY_TEMPLATES: readonly RuleTemplateSpec[] = RULE_TEMPLATES.filter(
  (spec) => spec.category === "proxy"
);

export function RuleTemplatesDrawer({
  open,
  draftRules,
  topology,
  policies,
  onApplyRules,
  onClose,
}: RuleTemplatesDrawerProps) {
  const { t } = useTranslation();
  const [selectedProxyTarget, setSelectedProxyTarget] = useState<TargetRef | null | undefined>(
    undefined
  );

  useEffect(() => {
    if (!open) {
      setSelectedProxyTarget(undefined);
    }
  }, [open]);

  const fallbackProxyTarget = useMemo(() => defaultProxyTarget(topology), [topology]);
  const proxyTarget = useMemo<TargetRef | null>(() => {
    if (selectedProxyTarget === undefined) {
      return fallbackProxyTarget;
    }
    if (selectedProxyTarget === null) {
      return null;
    }
    return resolveCompiledTargetName(selectedProxyTarget, topology, policies)
      ? selectedProxyTarget
      : fallbackProxyTarget;
  }, [selectedProxyTarget, fallbackProxyTarget, topology, policies]);

  const directPlans = useMemo(
    () =>
      DIRECT_TEMPLATES.map((spec) => ({
        spec,
        plan: planRuleTemplateApplication(spec.id, draftRules),
      })),
    [draftRules]
  );

  const proxyPlans = useMemo(
    () =>
      PROXY_TEMPLATES.map((spec) => ({
        spec,
        plan: planRuleTemplateApplication(spec.id, draftRules, proxyTarget ?? undefined),
      })),
    [draftRules, proxyTarget]
  );

  const renderTemplateRow = (
    spec: RuleTemplateSpec,
    plan: ReturnType<typeof planRuleTemplateApplication>,
    disabledBecauseTargetMissing: boolean
  ) => {
    const allCovered = plan.rulesToAdd.length === 0;
    const disabled = allCovered || disabledBecauseTargetMissing;

    return (
      <ListRow key={spec.id} hoverable>
        <div className="min-w-0 flex-1 space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-body font-medium text-fg">
              {t(`rules.templates.items.${spec.id}.name`)}
            </span>
            {allCovered ? (
              <Badge variant="neutral">{t("rules.templates.allCovered")}</Badge>
            ) : (
              <Num className="text-caption text-fg-muted">
                {t("rules.templates.newCount", { count: plan.rulesToAdd.length })}
                {plan.skippedCount > 0
                  ? ` · ${t("rules.templates.coveredCount", { count: plan.skippedCount })}`
                  : ""}
              </Num>
            )}
          </div>
          <p className="text-caption text-fg-muted">
            {t(`rules.templates.items.${spec.id}.description`)}
          </p>
        </div>
        <Button
          size="xs"
          variant="secondary"
          disabled={disabled}
          onClick={() => onApplyRules(plan.rulesToAdd)}
        >
          {t("rules.templates.add")}
        </Button>
      </ListRow>
    );
  };

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("rules.templates.title")}
      subtitle={t("rules.templates.subtitle")}
      closeLabel={t("rules.templates.closeLabel")}
      className="max-w-xl"
      footer={
        <>
          <span className="mr-auto text-caption text-fg-muted">
            {t("rules.templates.draftNote")}
          </span>
          <Button size="sm" variant="secondary" onClick={onClose}>
            {t("ui.close")}
          </Button>
        </>
      }
    >
      <DrawerSections>
        <DrawerSection
          title={t("rules.templates.directSection")}
          badge={
            <Badge variant="neutral" mono>
              {directPlans.length}
            </Badge>
          }
          description={t("rules.templates.directSectionDesc")}
        >
          <ListGroup>
            {directPlans.map(({ spec, plan }) => renderTemplateRow(spec, plan, false))}
          </ListGroup>
        </DrawerSection>

        <DrawerSection
          title={t("rules.templates.proxySection")}
          badge={
            <Badge variant="neutral" mono>
              {proxyPlans.length}
            </Badge>
          }
          description={t("rules.templates.proxySectionDesc")}
        >
          <div className="space-y-3">
            <div className="space-y-1.5">
              <span className="block text-caption font-medium text-fg-secondary">
                {t("rules.templates.proxyTargetLabel")}
              </span>
              <RuleTargetSelect
                value={proxyTarget}
                onChange={setSelectedProxyTarget}
                topology={topology}
                policies={policies}
                groupsOnly
                allowEmpty
                ariaLabel={t("rules.templates.proxyTargetAria")}
              />
            </div>

            {proxyTarget === null && (
              <InlineAlert variant="warning">{t("rules.templates.noProxyTarget")}</InlineAlert>
            )}

            <ListGroup>
              {proxyPlans.map(({ spec, plan }) =>
                renderTemplateRow(spec, plan, proxyTarget === null)
              )}
            </ListGroup>
          </div>
        </DrawerSection>
      </DrawerSections>
    </RightDrawer>
  );
}
