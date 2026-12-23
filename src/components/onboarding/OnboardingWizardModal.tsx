import { useEffect, useRef, useState } from "react";
import type { TFunction } from "i18next";
import { Check, CheckCircle2, ChevronDown, ChevronUp, Loader2, Plus } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  EmptyState,
  Icon,
  InlineAlert,
  Modal,
  ModalFooter,
  ModalHeader,
  Num,
  SelectableCard,
  TextButton,
} from "@/components/ui";
import {
  applyScenarioPresetsToOverrides,
  SCENARIO_PRESETS,
  type ScenarioPresetId,
} from "@/lib/policyTemplates";
import { proxyModeLabel } from "@/lib/proxyModes";
import { useAppStore, type AppState } from "@/stores/useAppStore";
import type { ProxyMode } from "@/types/vanta";
import { FirstConnectionChecklist } from "./FirstConnectionChecklist";

export interface OnboardingWizardModalProps {
  open: boolean;
  suspended?: boolean;
  onClose: () => void;
}

type WizardStep = 1 | 2 | 3;
type TakeoverChoice = "systemProxy" | "tun";

const MODE_OPTIONS: ReadonlyArray<{
  id: ProxyMode;
  recommended?: boolean;
  titleKey:
    "dashboard.proxyModes.rule" | "dashboard.proxyModes.global" | "dashboard.proxyModes.direct";
  descriptionKey:
    | "onboarding.steps.configure.modes.rule"
    | "onboarding.steps.configure.modes.global"
    | "onboarding.steps.configure.modes.direct";
}> = [
  {
    id: "rule",
    recommended: true,
    titleKey: "dashboard.proxyModes.rule",
    descriptionKey: "onboarding.steps.configure.modes.rule",
  },
  {
    id: "global",
    titleKey: "dashboard.proxyModes.global",
    descriptionKey: "onboarding.steps.configure.modes.global",
  },
  {
    id: "direct",
    titleKey: "dashboard.proxyModes.direct",
    descriptionKey: "onboarding.steps.configure.modes.direct",
  },
];

const STEP_TITLE_KEYS: Readonly<
  Record<
    WizardStep,
    | "onboarding.steps.import.title"
    | "onboarding.steps.configure.title"
    | "onboarding.steps.connect.title"
  >
> = {
  1: "onboarding.steps.import.title",
  2: "onboarding.steps.configure.title",
  3: "onboarding.steps.connect.title",
};

const SCENARIO_PRESET_SPECS_BY_ID = new Map(SCENARIO_PRESETS.map((spec) => [spec.id, spec]));

function resolveTunDescriptionKey(
  tunSupported: boolean,
  serviceInstalled: boolean
):
  | "onboarding.steps.configure.takeover.tunUnsupported"
  | "onboarding.steps.configure.takeover.tunWithInstallNote"
  | "onboarding.steps.configure.takeover.tun" {
  if (!tunSupported) return "onboarding.steps.configure.takeover.tunUnsupported";
  if (!serviceInstalled) return "onboarding.steps.configure.takeover.tunWithInstallNote";
  return "onboarding.steps.configure.takeover.tun";
}

function resolveTakeoverFailureMessage(
  state: Pick<
    AppState,
    "coreRunning" | "tunSupported" | "tunEnabled" | "systemProxy" | "lastError"
  >,
  selectedTakeover: TakeoverChoice,
  t: TFunction
): string | null {
  const useTun = selectedTakeover === "tun" && state.tunSupported;
  const takeoverActive = useTun ? state.tunEnabled : state.systemProxy;
  if (state.coreRunning && takeoverActive) return null;
  if (!state.coreRunning) {
    return state.lastError || t("onboarding.steps.connect.coreStartFailed");
  }
  if (useTun) {
    return state.lastError || t("onboarding.steps.connect.tunEnableFailed");
  }
  return state.lastError || t("onboarding.steps.connect.systemProxyFailed");
}

export function OnboardingWizardModal({
  open,
  suspended = false,
  onClose,
}: OnboardingWizardModalProps) {
  const { t } = useTranslation();
  const profiles = useAppStore((s) => s.profiles);
  const activeProfileId = useAppStore((s) => s.activeProfileId);
  const composition = useAppStore((s) => s.composition);
  const coreRunning = useAppStore((s) => s.coreRunning);
  const systemProxy = useAppStore((s) => s.systemProxy);
  const tunEnabled = useAppStore((s) => s.tunEnabled);
  const tunSupported = useAppStore((s) => s.tunSupported);
  const serviceInstalled = useAppStore((s) => s.serviceInstalled);
  const overridesHydrated = useAppStore((s) => s.overridesHydrated);
  const setMode = useAppStore((s) => s.setMode);
  const startCore = useAppStore((s) => s.startCore);
  const toggleSystemProxy = useAppStore((s) => s.toggleSystemProxy);
  const toggleTun = useAppStore((s) => s.toggleTun);
  const commitPolicyOverrides = useAppStore((s) => s.commitPolicyOverrides);
  const openAddProfileModal = useAppStore((s) => s.openAddProfileModal);
  const setOnboardingCompleted = useAppStore((s) => s.setOnboardingCompleted);

  const [step, setStep] = useState<WizardStep>(1);
  const [selectedMode, setSelectedMode] = useState<ProxyMode>("rule");
  const [selectedTakeover, setSelectedTakeover] = useState<TakeoverChoice>("systemProxy");
  const [selectedPresets, setSelectedPresets] = useState<ScenarioPresetId[]>([]);
  const [modeGuideExpanded, setModeGuideExpanded] = useState(false);
  const [applying, setApplying] = useState(false);
  const [appliedOnce, setAppliedOnce] = useState(false);
  const [applyWarning, setApplyWarning] = useState<string | null>(null);
  const [applyWarningVariant, setApplyWarningVariant] = useState<"warning" | "error">("warning");

  const prevOpenRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (open && !prevOpenRef.current) {
      const state = useAppStore.getState();
      setStep(1);
      setSelectedMode(state.mode);
      setSelectedTakeover(state.tunEnabled && state.tunSupported ? "tun" : "systemProxy");
      setSelectedPresets([]);
      setModeGuideExpanded(false);
      setApplying(false);
      setAppliedOnce(false);
      setApplyWarning(null);
      setApplyWarningVariant("warning");
    }
    prevOpenRef.current = open;
  }, [open]);

  useEffect(() => {
    if (!tunSupported && selectedTakeover === "tun") {
      setSelectedTakeover("systemProxy");
    }
  }, [tunSupported, selectedTakeover]);

  const modalOpen = open && !suspended;
  const primaryProfileId = composition.sources[0]?.profileId ?? activeProfileId;
  const activeProfile = profiles.find((p) => p.id === primaryProfileId) ?? profiles[0];

  const togglePreset = (id: ScenarioPresetId) => {
    setSelectedPresets((prev) =>
      prev.includes(id) ? prev.filter((item) => item !== id) : [...prev, id]
    );
  };

  const completeAndClose = () => {
    setOnboardingCompleted(true);
    onClose();
  };

  const applyPresetsIfNeeded = async () => {
    if (selectedPresets.length === 0 || !overridesHydrated) return;

    try {
      await useAppStore.getState().loadPolicyWorkspace();
    } catch {}

    const stateBeforePresets = useAppStore.getState();
    const plan = applyScenarioPresetsToOverrides(
      stateBeforePresets.policySaved,
      selectedPresets,
      stateBeforePresets.policyWorkspace?.topology
    );
    if (plan.addedPolicies.length === 0) return;

    try {
      const result = await commitPolicyOverrides(
        (state) =>
          applyScenarioPresetsToOverrides(
            state.policySaved,
            selectedPresets,
            useAppStore.getState().policyWorkspace?.topology
          ).next,
        { silentSuccess: true }
      );
      if (!mountedRef.current || result?.applied) return;
      const detail =
        result?.runtimeError?.message ||
        result?.diagnostics.find((d) => d.severity === "error")?.message ||
        useAppStore.getState().policyLastRuntimeError?.message ||
        t("onboarding.steps.connect.presetsFailed");
      setApplyWarningVariant("warning");
      setApplyWarning(detail);
    } catch (err) {
      if (!mountedRef.current) return;
      setApplyWarningVariant("warning");
      setApplyWarning(
        err instanceof Error ? err.message : t("onboarding.steps.connect.presetsFailed")
      );
    }
  };

  const handleApplyAndConnect = async () => {
    if (applying) return;
    setApplying(true);
    setApplyWarning(null);
    setApplyWarningVariant("warning");
    try {
      await setMode(selectedMode);
      await applyPresetsIfNeeded();

      if (!useAppStore.getState().coreRunning) {
        await startCore();
      }

      const afterStart = useAppStore.getState();
      if (!afterStart.coreRunning) {
        if (mountedRef.current) {
          setAppliedOnce(false);
          setApplyWarningVariant("error");
          setApplyWarning(afterStart.lastError || t("onboarding.steps.connect.coreStartFailed"));
        }
        return;
      }

      if (selectedTakeover === "tun" && afterStart.tunSupported) {
        if (!afterStart.tunEnabled) {
          await toggleTun(true);
        }
      } else if (!afterStart.systemProxy) {
        await toggleSystemProxy(true);
      }

      if (!mountedRef.current) return;
      const failureMessage = resolveTakeoverFailureMessage(
        useAppStore.getState(),
        selectedTakeover,
        t
      );
      if (failureMessage !== null) {
        setAppliedOnce(false);
        setApplyWarningVariant("error");
        setApplyWarning(failureMessage);
      } else {
        setAppliedOnce(true);
      }
    } finally {
      if (mountedRef.current) {
        setApplying(false);
      }
    }
  };

  const useTun = selectedTakeover === "tun" && tunSupported;
  const takeoverReady = useTun ? tunEnabled : systemProxy;
  const needsApply = !appliedOnce || !coreRunning || !takeoverReady;
  const stepTitle = t(STEP_TITLE_KEYS[step]);
  const applyButtonLabel = needsApply
    ? t("onboarding.steps.connect.applyAndConnect")
    : t("onboarding.steps.connect.reapply");

  return (
    <Modal
      open={modalOpen}
      onClose={onClose}
      ariaLabel={t("onboarding.title")}
      closeDisabled={applying}
      className="flex max-h-[85vh] w-full max-w-xl flex-col overflow-hidden"
    >
      <ModalHeader
        title={t("onboarding.title")}
        subtitle={
          <span className="inline-flex items-center gap-2">
            <span>{t("onboarding.stepIndicator", { current: step, total: 3 })}</span>
            <span>·</span>
            <span>{stepTitle}</span>
          </span>
        }
        onClose={onClose}
        closeDisabled={applying}
      />

      <div className="flex shrink-0 items-center gap-1.5 border-b border-line px-5 py-2">
        {([1, 2, 3] as const).map((index) => (
          <div
            key={index}
            className={
              index <= step
                ? "h-1 flex-1 rounded-full bg-accent transition-colors"
                : "h-1 flex-1 rounded-full bg-line transition-colors"
            }
          />
        ))}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">
        {step === 1 && (
          <div className="space-y-4">
            <p className="text-body text-fg-secondary">
              {t("onboarding.steps.import.description")}
            </p>

            {profiles.length > 0 ? (
              <div className="flex items-center justify-between gap-3 rounded-lg border border-line bg-subtle/30 px-4 py-3">
                <div className="flex min-w-0 items-start gap-2.5">
                  <Icon icon={CheckCircle2} size="md" className="mt-0.5 shrink-0 text-success" />
                  <div className="min-w-0">
                    <div className="text-body font-medium text-fg">
                      {t("onboarding.steps.import.readyTitle", { count: profiles.length })}
                    </div>
                    {activeProfile && (
                      <div className="mt-0.5 flex flex-wrap items-center gap-1.5 text-caption text-fg-secondary">
                        <span className="truncate">{activeProfile.name}</span>
                        <span>·</span>
                        <Num>
                          {t("profiles.row.nodeRuleSummary", {
                            nodes: activeProfile.nodeCount,
                            rules: activeProfile.ruleCount,
                          })}
                        </Num>
                      </div>
                    )}
                  </div>
                </div>
                <Button size="sm" variant="secondary" onClick={() => openAddProfileModal()}>
                  <Icon icon={Plus} size="sm" />
                  {t("onboarding.steps.import.addAnother")}
                </Button>
              </div>
            ) : (
              <EmptyState
                className="rounded-lg border border-line bg-subtle/30 px-5 py-6 text-fg-secondary"
                action={
                  <Button variant="primary" size="md" onClick={() => openAddProfileModal()}>
                    <Icon icon={Plus} size="sm" />
                    {t("onboarding.steps.import.importButton")}
                  </Button>
                }
              >
                {t("onboarding.steps.import.emptyHint")}
              </EmptyState>
            )}
          </div>
        )}

        {step === 2 && (
          <div className="space-y-5">
            <div className="space-y-2">
              <div className="flex items-center justify-between gap-2">
                <div className="text-caption font-medium text-fg-secondary">
                  {t("onboarding.steps.configure.modeLabel")}
                </div>
                <TextButton
                  tone="accent"
                  className="gap-1 text-caption"
                  aria-expanded={modeGuideExpanded}
                  onClick={() => setModeGuideExpanded((prev) => !prev)}
                >
                  <span>{t("onboarding.steps.configure.compareToggle")}</span>
                  <Icon icon={modeGuideExpanded ? ChevronUp : ChevronDown} size="xs" />
                </TextButton>
              </div>

              {modeGuideExpanded && (
                <div className="space-y-1.5 rounded-md border border-line bg-subtle/30 px-3 py-2.5 text-caption leading-relaxed text-fg-secondary">
                  <p>{t("onboarding.steps.configure.compareBodyMode")}</p>
                  <p>{t("onboarding.steps.configure.compareBodyTakeover")}</p>
                </div>
              )}

              <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                {MODE_OPTIONS.map((option) => {
                  const active = selectedMode === option.id;
                  return (
                    <SelectableCard
                      key={option.id}
                      active={active}
                      onClick={() => setSelectedMode(option.id)}
                      className="flex flex-col justify-between gap-1.5"
                    >
                      <div className="flex items-center justify-between gap-1.5">
                        <span className="flex items-center gap-1.5 text-body font-medium text-fg">
                          <span>{t(option.titleKey)}</span>
                          {option.recommended && (
                            <Badge variant="accent">{t("onboarding.recommended")}</Badge>
                          )}
                        </span>
                        {active && <Icon icon={Check} size="sm" className="shrink-0 text-accent" />}
                      </div>
                      <span className="text-caption leading-relaxed text-fg-secondary">
                        {t(option.descriptionKey)}
                      </span>
                    </SelectableCard>
                  );
                })}
              </div>
            </div>

            <div className="space-y-2">
              <div className="text-caption font-medium text-fg-secondary">
                {t("onboarding.steps.configure.takeoverLabel")}
              </div>
              <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <SelectableCard
                  active={selectedTakeover === "systemProxy"}
                  onClick={() => setSelectedTakeover("systemProxy")}
                  className="flex flex-col justify-between gap-1.5"
                >
                  <div className="flex items-center justify-between gap-1.5">
                    <span className="flex items-center gap-1.5 text-body font-medium text-fg">
                      <span>{t("dashboard.controls.systemProxy.label")}</span>
                      <Badge variant="accent">{t("onboarding.recommended")}</Badge>
                    </span>
                    {selectedTakeover === "systemProxy" && (
                      <Icon icon={Check} size="sm" className="shrink-0 text-accent" />
                    )}
                  </div>
                  <span className="text-caption leading-relaxed text-fg-secondary">
                    {t("onboarding.steps.configure.takeover.systemProxy")}
                  </span>
                </SelectableCard>

                <SelectableCard
                  active={selectedTakeover === "tun"}
                  disabled={!tunSupported}
                  onClick={() => {
                    if (tunSupported) setSelectedTakeover("tun");
                  }}
                  className="flex flex-col justify-between gap-1.5"
                >
                  <div className="flex items-center justify-between gap-1.5">
                    <span className="text-body font-medium text-fg">
                      {t("onboarding.steps.configure.takeover.tunTitle")}
                    </span>
                    {selectedTakeover === "tun" && (
                      <Icon icon={Check} size="sm" className="shrink-0 text-accent" />
                    )}
                  </div>
                  <span className="text-caption leading-relaxed text-fg-secondary">
                    {t(resolveTunDescriptionKey(tunSupported, serviceInstalled))}
                  </span>
                </SelectableCard>
              </div>
            </div>

            <div className="space-y-2">
              <div className="flex items-center gap-2">
                <span className="text-caption font-medium text-fg-secondary">
                  {t("onboarding.steps.configure.scenariosLabel")}
                </span>
                <Badge variant="neutral">{t("onboarding.optional")}</Badge>
              </div>
              {!overridesHydrated && (
                <p className="text-caption text-fg-muted">
                  {t("onboarding.steps.configure.scenariosUnavailable")}
                </p>
              )}
              <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                {SCENARIO_PRESETS.map((spec) => {
                  const active = selectedPresets.includes(spec.id);
                  return (
                    <SelectableCard
                      key={spec.id}
                      active={active}
                      disabled={!overridesHydrated}
                      onClick={() => togglePreset(spec.id)}
                      className="flex flex-col justify-between gap-1.5"
                    >
                      <div className="flex items-center justify-between gap-1.5">
                        <span className="text-body font-medium text-fg">{t(spec.nameKey)}</span>
                        {active && <Icon icon={Check} size="sm" className="shrink-0 text-accent" />}
                      </div>
                      <span className="text-caption leading-relaxed text-fg-secondary">
                        {t(spec.descriptionKey)}
                      </span>
                    </SelectableCard>
                  );
                })}
              </div>
            </div>
          </div>
        )}

        {step === 3 && (
          <div className="space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-line bg-subtle/30 px-4 py-3">
              <div className="min-w-0 space-y-1">
                <div className="text-caption font-medium text-fg-secondary">
                  {t("onboarding.steps.connect.summaryTitle")}
                </div>
                <div className="flex flex-wrap items-center gap-1.5 text-xs text-fg">
                  <Badge variant="neutral">{proxyModeLabel(selectedMode)}</Badge>
                  <Badge variant="neutral">
                    {useTun
                      ? t("onboarding.steps.configure.takeover.tunTitle")
                      : t("dashboard.controls.systemProxy.label")}
                  </Badge>
                  {selectedPresets.map((id) => {
                    const spec = SCENARIO_PRESET_SPECS_BY_ID.get(id);
                    if (!spec) return null;
                    return (
                      <Badge key={id} variant="accent">
                        {t(spec.nameKey)}
                      </Badge>
                    );
                  })}
                </div>
              </div>
              <Button
                variant={needsApply ? "primary" : "secondary"}
                size="sm"
                disabled={applying}
                onClick={() => void handleApplyAndConnect()}
              >
                {applying ? (
                  <>
                    <Icon icon={Loader2} size="xs" className="animate-spin" />
                    {t("onboarding.steps.connect.applying")}
                  </>
                ) : (
                  applyButtonLabel
                )}
              </Button>
            </div>

            {applyWarning && (
              <InlineAlert variant={applyWarningVariant}>{applyWarning}</InlineAlert>
            )}

            <FirstConnectionChecklist compact />
          </div>
        )}
      </div>

      <ModalFooter className="justify-between">
        <div>
          {step < 3 ? (
            <Button variant="ghost" size="md" onClick={completeAndClose}>
              {t("onboarding.actions.skip")}
            </Button>
          ) : (
            <Button variant="secondary" size="md" disabled={applying} onClick={() => setStep(2)}>
              {t("onboarding.actions.back")}
            </Button>
          )}
        </div>
        <div className="flex items-center gap-2">
          {step === 2 && (
            <Button variant="secondary" size="md" onClick={() => setStep(1)}>
              {t("onboarding.actions.back")}
            </Button>
          )}
          {step === 1 && (
            <Button
              variant="primary"
              size="md"
              disabled={profiles.length === 0}
              onClick={() => setStep(2)}
            >
              {t("onboarding.actions.next")}
            </Button>
          )}
          {step === 2 && (
            <Button variant="primary" size="md" onClick={() => setStep(3)}>
              {t("onboarding.actions.next")}
            </Button>
          )}
          {step === 3 && (
            <Button variant="primary" size="md" disabled={applying} onClick={completeAndClose}>
              {t("onboarding.actions.finish")}
            </Button>
          )}
        </div>
      </ModalFooter>
    </Modal>
  );
}
