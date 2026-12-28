import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useLatestRequest } from "@/hooks/useLatestRequest";
import {
  getMihomoRuleProviders,
  getMihomoRules,
  getRuleWorkspace,
  isTauriRuntime,
  listRemoteSources,
  onRemoteSourcesChanged,
} from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import { renderRuleLine } from "@/lib/ruleRuntime";
import type {
  PlannedRule,
  Policy,
  RemoteSourceView,
  Rule,
  RuleItem,
  RuleProviderSummary,
  RuleWorkspace,
} from "@/types/vanta";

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

const EMPTY_WORKSPACE: WorkspaceState = { data: null, loading: false, error: null };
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

function runtimeRuleLine(rule: RuleItem): string {
  const type = rule.type.toUpperCase().replace(/[^A-Z0-9]/g, "");
  if (type === "MATCH" || type === "FINAL") return `MATCH,${rule.proxy}`;
  return `${rule.type},${rule.payload},${rule.proxy}`;
}

function demoRuleTargetName(target: Rule["target"], policies: readonly Policy[]): string {
  switch (target.kind) {
    case "builtin":
      return target.name;
    case "mainGroup":
    case "profileDefault":
      return "PROXY";
    case "profileGroup":
      return target.group;
    case "policy":
      return policies.find((policy) => policy.id === target.id)?.name ?? target.id;
  }
}

function demoWorkspace(): RuleWorkspace {
  const state = useAppStore.getState();
  const profile = state.profiles.find((item) => item.id === state.activeProfileId);
  const profileRules: PlannedRule[] = state.rules.map((rule, index) => ({
    id: `profile:${index}`,
    line: runtimeRuleLine(rule),
    source: "profile",
  }));
  const customRules: PlannedRule[] = state.policySaved.rules
    .filter((rule) => rule.enabled && rule.condition.trim().length > 0)
    .map((rule) => {
      const targetName = demoRuleTargetName(rule.target, state.policySaved.policies);
      return {
        id: `custom:${rule.id}`,
        line: renderRuleLine(rule.condition, targetName, rule.modifiers ?? []),
        source: "custom" as const,
      };
    });
  return {
    profileId: profile?.id ?? null,
    profileName: profile?.name ?? null,
    profileUpdatedAt: profile?.updatedAt ?? 0,
    profileRules,
    expectedRules: [...customRules, ...profileRules],
  };
}

export function useRulesData() {
  const { t } = useTranslation();
  const activeProfileId = useAppStore((state) => state.activeProfileId);
  const composition = useAppStore((state) => state.composition);
  const profileUpdatedAt = useAppStore((state) =>
    Math.max(
      0,
      ...state.composition.sources.map(
        (source) => state.profiles.find((p) => p.id === source.profileId)?.updatedAt ?? 0
      )
    )
  );
  const savedRules = useAppStore((state) => state.policySaved.rules);
  const savedPolicies = useAppStore((state) => state.policySaved.policies);
  const coreRunning = useAppStore((state) => state.coreRunning);

  const [workspace, setWorkspace] = useState<WorkspaceState>(EMPTY_WORKSPACE);
  const [runtime, setRuntime] = useState<RuntimeRulesState>(EMPTY_RUNTIME);
  const [remoteSourceCount, setRemoteSourceCount] = useState<number | null>(null);
  const { begin: beginWorkspaceRequest, isLatest: isWorkspaceRequestLatest } = useLatestRequest();
  const { begin: beginRuntimeRequest, isLatest: isRuntimeRequestLatest } = useLatestRequest();

  const refreshWorkspace = useCallback(async () => {
    const request = beginWorkspaceRequest();
    setWorkspace((current) => ({ ...current, loading: true, error: null }));
    try {
      const next = isTauriRuntime() ? await getRuleWorkspace() : demoWorkspace();
      if (!isWorkspaceRequestLatest(request)) return;
      if (!next) throw new Error(t("rules.errors.workspaceUnavailable"));
      setWorkspace({ data: next, loading: false, error: null });
    } catch (error) {
      if (!isWorkspaceRequestLatest(request)) return;
      setWorkspace({ data: null, loading: false, error: errorText(error) });
    }
  }, [beginWorkspaceRequest, isWorkspaceRequestLatest, t]);

  useEffect(() => {
    void refreshWorkspace();
  }, [activeProfileId, composition, profileUpdatedAt, savedRules, savedPolicies, refreshWorkspace]);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    const requestSeq = { current: 0 };
    void onRemoteSourcesChanged((rows: RemoteSourceView[]) => {
      requestSeq.current += 1;
      if (!cancelled) setRemoteSourceCount(rows.length);
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    const seq = requestSeq.current;
    listRemoteSources()
      .then((rows) => {
        if (!cancelled && requestSeq.current === seq) setRemoteSourceCount(rows.length);
      })
      .catch(() => {
        if (!cancelled && requestSeq.current === seq) setRemoteSourceCount(null);
      });
    return () => {
      cancelled = true;
      unlisten?.();
    };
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
    remoteSourceCount,
    refreshWorkspace,
    refreshRuntime,
  };
}
