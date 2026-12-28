import { useEffect, useMemo, useState, type ReactNode } from "react";
import { Check, RotateCcw, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Button,
  Icon,
  InlineAlert,
  Num,
  PageContainer,
  PageHeader,
  SegmentedControl,
  ToolbarGroup,
} from "@/components/ui";
import { AppSplitRoutingDrawer } from "@/components/rules/AppSplitRoutingDrawer";
import { MisrouteDiagnosticsDrawer } from "@/components/rules/MisrouteDiagnosticsDrawer";
import { MyRulesEditor } from "@/components/rules/MyRulesEditor";
import { ProfileRulesView } from "@/components/rules/ProfileRulesView";
import { RemoteRulesSection } from "@/components/rules/RemoteRulesSection";
import { RuleOrderRail, type RuleOrderTab } from "@/components/rules/RuleOrderRail";
import { RuleTemplatesDrawer } from "@/components/rules/RuleTemplatesDrawer";
import { RuntimeRules } from "@/components/rules/RuntimeRules";
import { useRulesData } from "@/components/rules/useRulesData";
import { analyzeMisroutes } from "@/lib/misrouteHeuristics";
import { effectiveProfileRuleCount } from "@/lib/ruleRuntime";
import { canonicalEqual, countRuleChanges, createRuleId } from "@/lib/policyDraft";
import { validateDraftLocally } from "@/lib/policyModel";
import { formatClockTime } from "@/lib/format";
import { useAppStore } from "@/stores/useAppStore";

type RuleTab = RuleOrderTab;
type ActiveRuleDrawer = "templates" | "misroute" | "apps" | null;

export function RulesPage() {
  const { t } = useTranslation();
  const policySaved = useAppStore((s) => s.policySaved);
  const filterInfoNodes = useAppStore((s) => s.filterInfoNodes);
  const policyDraft = useAppStore((s) => s.policyDraft);
  const policyWorkspace = useAppStore((s) => s.policyWorkspace);
  const policyApplyState = useAppStore((s) => s.policyApplyState);
  const policyLastApplyDiagnostics = useAppStore((s) => s.policyLastApplyDiagnostics);
  const runtimeError = useAppStore((s) => s.policyLastRuntimeError);
  const externalConflict = useAppStore((s) => s.policyExternalConflict);

  const loadPolicyWorkspace = useAppStore((s) => s.loadPolicyWorkspace);
  const openTargetDiagnostics = useAppStore((s) => s.openTargetDiagnostics);
  const dispatchPolicyDraft = useAppStore((s) => s.dispatchPolicyDraft);
  const discardPolicyDraft = useAppStore((s) => s.discardPolicyDraft);
  const applyPolicyDraft = useAppStore((s) => s.applyPolicyDraft);
  const clearPolicyRuntimeError = useAppStore((s) => s.clearPolicyRuntimeError);
  const resolveExternalConflict = useAppStore((s) => s.resolveExternalConflict);
  const openPolicy = useAppStore((s) => s.openPolicy);

  const profiles = useAppStore((state) => state.profiles);
  const activeProfileId = useAppStore((state) => state.activeProfileId);
  const composition = useAppStore((state) => state.composition);
  const coreRunning = useAppStore((state) => state.coreRunning);
  const mode = useAppStore((state) => state.mode);
  const connections = useAppStore((state) => state.connections);
  const targetDiagnosticsOpen = useAppStore((state) => state.targetDiagnostics.open);
  const [tab, setTab] = useState<RuleTab>("mine");
  const [activeDrawer, setActiveDrawer] = useState<ActiveRuleDrawer>(null);

  const { workspace, runtime, remoteSourceCount, refreshWorkspace, refreshRuntime } =
    useRulesData();
  const profileRulesError = workspace.error ?? workspace.data?.profileRulesError ?? null;
  const expectedRulesError = workspace.error ?? workspace.data?.expectedRulesError ?? null;
  const profileRuleCount = expectedRulesError ? null : effectiveProfileRuleCount(workspace.data);
  const enabledProfiles = useMemo(
    () =>
      composition.sources
        .map((source) => profiles.find((profile) => profile.id === source.profileId))
        .filter((profile): profile is NonNullable<typeof profile> => Boolean(profile)),
    [profiles, composition.sources]
  );
  const activeProfile = useMemo(
    () => enabledProfiles[0] ?? profiles.find((profile) => profile.id === activeProfileId) ?? null,
    [enabledProfiles, profiles, activeProfileId]
  );
  const latestProfileUpdatedAt = useMemo(
    () => Math.max(0, ...enabledProfiles.map((profile) => profile.updatedAt)),
    [enabledProfiles]
  );

  useEffect(() => {
    void loadPolicyWorkspace();
  }, [loadPolicyWorkspace, activeProfileId, composition, latestProfileUpdatedAt]);

  useEffect(() => {
    if (tab === "runtime") void refreshRuntime();
  }, [tab, refreshRuntime, activeProfileId, composition, latestProfileUpdatedAt]);

  useEffect(() => {
    if (targetDiagnosticsOpen) setActiveDrawer(null);
  }, [targetDiagnosticsOpen]);

  const misrouteFindings = useMemo(
    () => analyzeMisroutes(connections, policyDraft.rules, policyDraft.policies),
    [connections, policyDraft.rules, policyDraft.policies]
  );

  const uncoveredMisrouteCount = useMemo(
    () => misrouteFindings.filter((finding) => !finding.alreadyCoveredInDraft).length,
    [misrouteFindings]
  );

  const isDirty = useMemo(
    () => !canonicalEqual(policyDraft, policySaved),
    [policyDraft, policySaved]
  );
  const dirtyRuleCount = useMemo(
    () => (isDirty ? countRuleChanges(policySaved, policyDraft) : 0),
    [isDirty, policySaved, policyDraft]
  );

  const topology = policyWorkspace?.topology ?? null;
  const diagnostics = useMemo(() => {
    if (!isDirty) return policyLastApplyDiagnostics ?? policyWorkspace?.diagnostics ?? [];
    return validateDraftLocally(policyDraft, topology, undefined, filterInfoNodes);
  }, [
    isDirty,
    policyLastApplyDiagnostics,
    policyWorkspace?.diagnostics,
    policyDraft,
    topology,
    filterInfoNodes,
  ]);

  const saving = policyApplyState === "applying";

  const handleApply = async () => {
    const result = await applyPolicyDraft();
    if (result?.applied) {
      await Promise.all([refreshWorkspace(), refreshRuntime()]);
    }
  };

  function renderTabContent() {
    switch (tab) {
      case "mine":
        return (
          <MyRulesEditor
            activeProfileId={activeProfileId}
            draftRules={policyDraft.rules}
            policies={policyDraft.policies}
            topology={topology}
            diagnostics={diagnostics}
            onDispatch={dispatchPolicyDraft}
            onOpenPolicy={(id) => openPolicy(id)}
            onOpenTemplates={() => setActiveDrawer("templates")}
            onOpenApps={() => setActiveDrawer("apps")}
            onOpenMisroute={() => setActiveDrawer("misroute")}
            uncoveredMisrouteCount={uncoveredMisrouteCount}
          />
        );
      case "profile":
        return (
          <ProfileRulesView
            profileRules={workspace.data?.profileRules ?? []}
            loading={workspace.loading}
            error={profileRulesError}
            topology={topology}
            onRetry={() => void refreshWorkspace()}
          />
        );
      case "remote":
        return <RemoteRulesSection />;
      case "runtime":
        return (
          <RuntimeRules
            workspace={workspace}
            runtime={runtime}
            coreRunning={coreRunning}
            mode={mode}
            onRefresh={() => void refreshRuntime()}
            onOpenMisroute={() => setActiveDrawer("misroute")}
          />
        );
    }
  }

  const pageDescription = useMemo(() => {
    if (enabledProfiles.length >= 2) {
      const names = enabledProfiles.map((p) => p.name).join(" / ");
      return `${t("dashboard.profile.composedTitle", { count: enabledProfiles.length })} · ${names}`;
    }
    if (activeProfile) return activeProfile.name;
    return t("rules.page.noActiveProfile");
  }, [enabledProfiles, activeProfile, t]);

  const railTrailing = useMemo((): ReactNode => {
    if (tab === "mine") {
      if (isDirty) {
        return (
          <span className="text-warning">
            {dirtyRuleCount > 0
              ? t("rules.page.rail.dirtyCount", { count: dirtyRuleCount })
              : t("rules.page.rail.dirtyGeneric")}
          </span>
        );
      }
      if (expectedRulesError) {
        return <span className="text-warning">{t("rules.page.rail.profileError")}</span>;
      }
      return coreRunning ? t("rules.page.rail.coreRunning") : t("rules.page.rail.coreStopped");
    }
    if (tab === "profile") return t("rules.page.rail.profileReadonly");
    if (tab === "runtime") {
      if (runtime.loading) return t("rules.runtime.summary.loading");
      if (runtime.fetchedAt !== null && !runtime.error) {
        return t("rules.page.rail.loaded", {
          count: runtime.rules.length,
          time: formatClockTime(new Date(runtime.fetchedAt)),
        });
      }
    }
    return null;
  }, [tab, isDirty, dirtyRuleCount, coreRunning, runtime, expectedRulesError, t]);

  const savebarNotice = dirtyRuleCount
    ? t("rules.page.savebar.ruleChanges", { count: dirtyRuleCount })
    : t("rules.page.savebar.notice");

  return (
    <PageContainer className="flex h-full min-h-0 flex-col gap-3">
      <PageHeader
        title={t("rules.page.title")}
        description={pageDescription}
        actions={
          <ToolbarGroup>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => {
                setActiveDrawer(null);
                openTargetDiagnostics();
              }}
            >
              {t("targetDiagnostics.openButton")}
            </Button>
            <SegmentedControl<RuleTab>
              value={tab}
              ariaLabel={t("rules.page.tabs.ariaLabel")}
              options={[
                { id: "mine", label: t("rules.page.tabs.mine") },
                { id: "profile", label: t("rules.page.tabs.profile") },
                { id: "remote", label: t("rules.page.tabs.remote") },
                { id: "runtime", label: t("rules.page.tabs.runtime") },
              ]}
              onChange={setTab}
            />
          </ToolbarGroup>
        }
      />

      {externalConflict && (
        <InlineAlert
          variant="warning"
          action={
            <ToolbarGroup>
              <Button
                size="xs"
                variant="secondary"
                onClick={() => resolveExternalConflict("reload")}
              >
                {t("policies.conflict.reload")}
              </Button>
              <Button size="xs" variant="ghost" onClick={() => resolveExternalConflict("keep")}>
                {t("policies.conflict.keep")}
              </Button>
            </ToolbarGroup>
          }
        >
          {t("policies.conflict.message")}
        </InlineAlert>
      )}

      {runtimeError && (
        <InlineAlert
          variant="error"
          action={
            <Button
              size="icon-xs"
              variant="ghost"
              aria-label={t("rules.page.dismissErrorAria")}
              onClick={clearPolicyRuntimeError}
            >
              <Icon icon={X} />
            </Button>
          }
        >
          {t("rules.page.saveErrorPrefix")}
          <Num className="break-all">{runtimeError.message}</Num>
        </InlineAlert>
      )}

      <RuleOrderRail
        activeTab={tab}
        mineCount={policyDraft.rules.length}
        remoteCount={remoteSourceCount}
        profileCount={profileRuleCount}
        onSelectTab={setTab}
        trailing={railTrailing}
      />

      <div className="flex min-h-0 flex-1 flex-col">{renderTabContent()}</div>

      {isDirty && (
        <div className="sticky bottom-0 mt-auto flex flex-wrap items-center justify-between gap-x-3 gap-y-2 rounded-lg border border-line-strong bg-card px-3 py-2">
          <span className="min-w-0 text-xs text-fg-secondary">{savebarNotice}</span>
          <ToolbarGroup className="shrink-0">
            <Button size="sm" variant="ghost" disabled={saving} onClick={discardPolicyDraft}>
              <Icon icon={RotateCcw} />
              {t("rules.page.discard")}
            </Button>
            <Button
              size="sm"
              variant="primary"
              disabled={saving}
              onClick={() => void handleApply()}
            >
              <Icon icon={Check} />
              {saving ? t("rules.page.applying") : t("rules.page.apply")}
            </Button>
          </ToolbarGroup>
        </div>
      )}

      <RuleTemplatesDrawer
        open={activeDrawer === "templates"}
        draftRules={policyDraft.rules}
        topology={topology}
        policies={policyDraft.policies}
        onApplyRules={(rules) => {
          dispatchPolicyDraft({ type: "addRules", rules, prepend: true });
          setTab("mine");
          setActiveDrawer(null);
        }}
        onClose={() => setActiveDrawer(null)}
      />

      <MisrouteDiagnosticsDrawer
        open={activeDrawer === "misroute"}
        findings={misrouteFindings}
        policies={policyDraft.policies}
        coreRunning={coreRunning}
        onAddDirectRule={(finding) => {
          dispatchPolicyDraft({
            type: "addRule",
            rule: {
              id: createRuleId(),
              condition: finding.suggestedCondition,
              target: { kind: "builtin", name: "DIRECT" },
              modifiers: finding.suggestedModifiers,
              enabled: true,
            },
            prepend: true,
          });
        }}
        onOpenPolicy={(id) => {
          setActiveDrawer(null);
          openPolicy(id);
        }}
        onDiagnoseHost={(host) => {
          setActiveDrawer(null);
          openTargetDiagnostics(host);
        }}
        onOpenTemplates={() => setActiveDrawer("templates")}
        onClose={() => setActiveDrawer(null)}
      />

      <AppSplitRoutingDrawer
        open={activeDrawer === "apps"}
        draftRules={policyDraft.rules}
        policies={policyDraft.policies}
        topology={topology}
        coreRunning={coreRunning}
        onDispatch={dispatchPolicyDraft}
        onClose={() => setActiveDrawer(null)}
      />
    </PageContainer>
  );
}
