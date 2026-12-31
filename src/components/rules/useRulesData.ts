import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useLatestRequest } from "@/hooks/useLatestRequest";
import { getMihomoRuleProviders, getMihomoRules, isTauriRuntime } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { RuleItem, RuleProviderSummary, RuleWorkspace } from "@/types/vanta";

export interface WorkspaceState {
  data: RuleWorkspace | null;
  loading: boolean;
  error: string | null;
}

export interface RuntimeRulesState {
  rules: RuleItem[];
  providers: RuleProviderSummary[];
  fetchedAt: number | null;
  providerFetchedAt: number | null;
  loading: boolean;
  error: string | null;
  providerError: string | null;
}

const EMPTY_RUNTIME: RuntimeRulesState = {
  rules: [],
  providers: [],
  fetchedAt: null,
  providerFetchedAt: null,
  loading: false,
  error: null,
  providerError: null,
};

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function settledFailure(result: PromiseSettledResult<unknown>, fallback: string): string {
  return result.status === "rejected" ? errorText(result.reason) : fallback;
}

export function useRulesData() {
  const { t } = useTranslation();
  const policyWorkspace = useAppStore((state) => state.policyWorkspace);
  const policyWorkspaceLoading = useAppStore((state) => state.policyWorkspaceLoading);
  const policyWorkspaceError = useAppStore((state) => state.policyWorkspaceError);
  const coreRunning = useAppStore((state) => state.coreRunning);

  const [runtime, setRuntime] = useState<RuntimeRulesState>(EMPTY_RUNTIME);
  const { begin: beginRuntimeRequest, isLatest: isRuntimeRequestLatest } = useLatestRequest();

  const workspace = useMemo<WorkspaceState>(
    () => ({
      data: policyWorkspace?.ruleWorkspace ?? null,
      loading: policyWorkspaceLoading,
      error: policyWorkspaceError,
    }),
    [policyWorkspace, policyWorkspaceLoading, policyWorkspaceError]
  );

  const refreshWorkspace = useCallback(async () => {
    await useAppStore.getState().loadPolicyWorkspace();
  }, []);

  const refreshRuntime = useCallback(async () => {
    const request = beginRuntimeRequest();
    if (!isTauriRuntime()) {
      setRuntime({
        rules: useAppStore.getState().rules,
        providers: [],
        fetchedAt: Date.now(),
        providerFetchedAt: Date.now(),
        loading: false,
        error: null,
        providerError: null,
      });
      return;
    }
    if (!coreRunning) {
      setRuntime(EMPTY_RUNTIME);
      return;
    }

    setRuntime((current) => ({
      ...current,
      loading: true,
      error: null,
      providerError: null,
    }));
    const [rulesResult, providersResult] = await Promise.allSettled([
      getMihomoRules(),
      getMihomoRuleProviders(),
    ]);
    if (!isRuntimeRequestLatest(request)) return;

    const rules = rulesResult.status === "fulfilled" ? rulesResult.value : null;
    if (!rules) {
      setRuntime({
        ...EMPTY_RUNTIME,
        error: settledFailure(rulesResult, t("rules.errors.runtimeUnavailable")),
      });
      return;
    }

    const providers = providersResult.status === "fulfilled" ? providersResult.value : null;
    const hasProviders = providers !== null;
    setRuntime({
      rules,
      providers: providers ?? [],
      fetchedAt: Date.now(),
      providerFetchedAt: hasProviders ? Date.now() : null,
      loading: false,
      error: null,
      providerError: hasProviders
        ? null
        : settledFailure(providersResult, t("rules.errors.runtimeUnavailable")),
    });
  }, [coreRunning, beginRuntimeRequest, isRuntimeRequestLatest, t]);

  return {
    workspace,
    runtime,
    refreshWorkspace,
    refreshRuntime,
  };
}
