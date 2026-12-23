import { useTranslation } from "react-i18next";
import { DashboardControls } from "@/components/dashboard/DashboardControls";
import { DashboardHero } from "@/components/dashboard/DashboardHero";
import { FirstConnectionChecklist } from "@/components/onboarding/FirstConnectionChecklist";
import { ProfileDialogs, useProfileDialogs } from "@/components/profiles/ProfileDialogs";
import { ProfileRow } from "@/components/profiles/ProfileRow";
import {
  Button,
  DetailRow,
  InlineAlert,
  Num,
  PageContainer,
  PageHeader,
  RowChevron,
  SectionLabel,
} from "@/components/ui";
import { useAppStore } from "@/stores/useAppStore";

export function DashboardPage() {
  const { t } = useTranslation();
  const binaryFound = useAppStore((s) => s.binaryFound);
  const startCore = useAppStore((s) => s.startCore);
  const coreRunning = useAppStore((s) => s.coreRunning);
  const systemProxy = useAppStore((s) => s.systemProxy);
  const desiredSystemProxy = useAppStore((s) => s.desiredSystemProxy);
  const toggleSystemProxy = useAppStore((s) => s.toggleSystemProxy);
  const lastError = useAppStore((s) => s.lastError);
  const profiles = useAppStore((s) => s.profiles);
  const activeProfileId = useAppStore((s) => s.activeProfileId);
  const composition = useAppStore((s) => s.composition);
  const compositionDiagnostics = useAppStore((s) => s.compositionDiagnostics);
  const setActivePage = useAppStore((s) => s.setActivePage);
  const onboardingCompleted = useAppStore((s) => s.onboardingCompleted);
  const setOnboardingOpen = useAppStore((s) => s.setOnboardingOpen);
  const setOnboardingCompleted = useAppStore((s) => s.setOnboardingCompleted);
  const dialogs = useProfileDialogs();

  const enabledProfiles = composition.sources
    .map((source) => profiles.find((p) => p.id === source.profileId))
    .filter((p): p is NonNullable<typeof p> => Boolean(p));

  let singleActiveProfile: (typeof profiles)[number] | undefined = enabledProfiles[0];
  if (enabledProfiles.length > 1) {
    singleActiveProfile = undefined;
  } else if (enabledProfiles.length === 0) {
    singleActiveProfile = profiles.find((p) => p.id === activeProfileId);
  }

  const multiSourceNodes =
    compositionDiagnostics && compositionDiagnostics.sourceCount === enabledProfiles.length
      ? compositionDiagnostics.proxyCount
      : enabledProfiles.reduce((acc, p) => acc + p.nodeCount, 0);
  const multiSourceRules =
    compositionDiagnostics && compositionDiagnostics.sourceCount === enabledProfiles.length
      ? compositionDiagnostics.ruleCount
      : enabledProfiles.reduce((acc, p) => acc + p.ruleCount, 0);

  return (
    <PageContainer className="pb-6">
      <PageHeader title={t("nav.dashboard")} />

      <div className="space-y-8">
        {!binaryFound && (
          <InlineAlert
            variant="warning"
            action={
              <Button size="sm" variant="primary" onClick={() => void startCore()}>
                {t("dashboard.missingBinary.retry")}
              </Button>
            }
          >
            {t("dashboard.missingBinary.description")}
          </InlineAlert>
        )}

        {coreRunning && desiredSystemProxy && !systemProxy && (
          <InlineAlert
            variant="warning"
            action={
              <Button size="sm" variant="secondary" onClick={() => void toggleSystemProxy(true)}>
                {t("dashboard.controls.systemProxy.restore")}
              </Button>
            }
          >
            {t("dashboard.controls.systemProxy.mismatch")}
          </InlineAlert>
        )}

        {coreRunning ? (
          <DashboardHero />
        ) : (
          <section className="pt-2">
            <h2 className="text-display font-semibold tracking-tight text-fg">
              {t("dashboard.coreStopped.title")}
            </h2>
            <p className="mt-1.5 text-xs text-fg-secondary">
              {t("dashboard.coreStopped.description")}
            </p>
            {lastError && <p className="mt-2 text-xs text-danger">{lastError}</p>}
            <Button variant="primary" size="md" className="mt-5" onClick={() => void startCore()}>
              {t("dashboard.coreStopped.start")}
            </Button>
          </section>
        )}

        {!onboardingCompleted && (
          <section aria-label={t("checklist.section")}>
            <div className="flex items-center justify-between gap-3">
              <SectionLabel>{t("checklist.section")}</SectionLabel>
              <div className="flex items-center gap-1.5">
                <Button size="xs" variant="secondary" onClick={() => setOnboardingOpen(true)}>
                  {t("checklist.openWizard")}
                </Button>
                <Button size="xs" variant="ghost" onClick={() => setOnboardingCompleted(true)}>
                  {t("checklist.dismiss")}
                </Button>
              </div>
            </div>
            <div className="mt-2">
              <FirstConnectionChecklist />
            </div>
          </section>
        )}

        <DashboardControls />

        <section aria-label={t("dashboard.profile.section")}>
          <SectionLabel>{t("dashboard.profile.section")}</SectionLabel>
          <div className="mt-2 border-y border-line">
            {enabledProfiles.length >= 2 ? (
              <DetailRow
                title={t("dashboard.profile.composedTitle", { count: enabledProfiles.length })}
                description={enabledProfiles.map((p) => p.name).join(" · ")}
                onClick={() => setActivePage("profiles")}
              >
                <span className="flex shrink-0 items-center gap-3">
                  <Num className="text-caption text-fg-muted">
                    {t("profiles.row.nodeRuleSummary", {
                      nodes: multiSourceNodes,
                      rules: multiSourceRules,
                    })}
                  </Num>
                  <RowChevron />
                </span>
              </DetailRow>
            ) : singleActiveProfile ? (
              <ProfileRow
                profile={singleActiveProfile}
                isActive
                showActiveState={false}
                onEditMeta={dialogs.openMeta}
                onEditYaml={dialogs.openYaml}
                onDelete={dialogs.requestDelete}
              />
            ) : (
              <DetailRow
                title={t("dashboard.profile.empty")}
                onClick={() => setActivePage("profiles")}
              >
                <RowChevron />
              </DetailRow>
            )}
          </div>
        </section>
      </div>

      <ProfileDialogs dialogs={dialogs} />
    </PageContainer>
  );
}
