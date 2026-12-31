import type { StateCreator } from "zustand";
import i18n from "@/i18n";
import {
  applyDraftCommand,
  canonicalEqual,
  canonicalizeOverrides,
  draftFingerprint,
  EMPTY_OVERRIDES_V2,
} from "@/lib/policyDraft";
import { showErrorToast } from "@/lib/toast";
import {
  applyOverrides as ipcApplyOverrides,
  dismissMigrationReport as ipcDismissMigrationReport,
  getPolicyWorkspace as ipcGetPolicyWorkspace,
} from "@/services/tauri";
import type {
  ApplyRuntimeError,
  LocalizedDiagnostic,
  OverrideFileV2,
  OverridesUpdatedEvent,
  PolicyWorkspace,
  Rule,
} from "@/types/vanta";
import type { AppState, PolicyDraftSliceState } from "../appState";

let workspaceRequestId = 0;

// Serialize apply mutations on the frontend so pending-apply hashes and echo
// suppression cannot interleave between the Policies page and external writers.
// Starts the task synchronously when idle so `applying` state is set before the
// first IPC await.
let applyBusy = false;
const applyWaiters: Array<() => void> = [];

function enqueueApply<T>(task: () => Promise<T>): Promise<T> {
  if (applyBusy) {
    return new Promise<T>((resolve, reject) => {
      applyWaiters.push(() => {
        void runTask(task).then(resolve, reject);
      });
    });
  }
  applyBusy = true;
  return runTask(task);
}

async function runTask<T>(task: () => Promise<T>): Promise<T> {
  try {
    return await task();
  } finally {
    const next = applyWaiters.shift();
    if (next) {
      next();
    } else {
      applyBusy = false;
    }
  }
}

function rulesEqual(a: Rule | undefined, b: Rule | undefined): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/**
 * Three-way reconcile committed rule changes (e.g. from PolicyEditorView) with dirty RulesPage
 * draft edits so neither side is silently dropped.
 */
function reconcileDirtyDraftRules(
  baseRules: readonly Rule[],
  committedRules: readonly Rule[],
  draftRules: readonly Rule[],
  validPolicyIds: ReadonlySet<string>
): { rules: Rule[]; hasConflict: boolean } {
  const baseById = new Map(baseRules.map((r) => [r.id, r]));
  const committedById = new Map(committedRules.map((r) => [r.id, r]));
  const draftById = new Map(draftRules.map((r) => [r.id, r]));

  let hasConflict = false;
  const mergedRules: Rule[] = [];
  const includedIds = new Set<string>();

  for (const draftRule of draftRules) {
    if (draftRule.target.kind === "policy" && !validPolicyIds.has(draftRule.target.id)) {
      continue;
    }
    const baseRule = baseById.get(draftRule.id);
    const committedRule = committedById.get(draftRule.id);
    const draftChanged = !rulesEqual(draftRule, baseRule);
    const committedChanged = !rulesEqual(committedRule, baseRule);

    if (!committedRule && baseRule) {
      if (draftChanged) {
        hasConflict = true;
        mergedRules.push(draftRule);
        includedIds.add(draftRule.id);
      }
      continue;
    }
    if (committedRule && committedChanged && !draftChanged) {
      mergedRules.push(committedRule);
      includedIds.add(committedRule.id);
      continue;
    }
    if (
      committedRule &&
      committedChanged &&
      draftChanged &&
      !rulesEqual(committedRule, draftRule)
    ) {
      hasConflict = true;
    }
    mergedRules.push(draftRule);
    includedIds.add(draftRule.id);
  }

  const committedAdditions = committedRules.filter(
    (r) => !baseById.has(r.id) && !draftById.has(r.id) && !includedIds.has(r.id)
  );
  return {
    rules: [...committedAdditions, ...mergedRules],
    hasConflict,
  };
}

/**
 * Overrides must be loaded before any draft can be edited or applied. Before a
 * successful load the empty `policySaved` placeholder is not a real overrides
 * file, so applying it would overwrite the user's backend configuration.
 */
function overridesNotReady(get: () => AppState, notify: boolean): boolean {
  if (get().overridesHydrated) return false;
  if (notify) {
    get().pushToast({
      title: i18n.t("policies.apply.failedTitle"),
      description: get().overridesLoadError ?? i18n.t("store.ui.loadBackendFailed"),
      variant: "error",
    });
  }
  return true;
}

function drainQueuedExternalEvent(
  get: () => AppState,
  set: (partial: Partial<AppState>) => void
): void {
  const queued = get().policyQueuedExternalEvent;
  if (!queued) return;
  set({ policyQueuedExternalEvent: null });
  get().receiveOverridesUpdated(queued);
}

export const createPolicyDraftSlice: StateCreator<AppState, [], [], PolicyDraftSliceState> = (
  set,
  get
) => ({
  policySaved: EMPTY_OVERRIDES_V2,
  policyDraft: EMPTY_OVERRIDES_V2,
  selectedPolicyId: null,
  newlyCreatedPolicyId: null,
  pendingFocusRuleForPolicyId: null,
  policyApplyState: "idle",
  policyWorkspace: null,
  policyWorkspaceLoading: false,
  policyWorkspaceError: null,
  policyLastApplyDiagnostics: null,
  policyLastRuntimeError: null,
  policyPendingApply: null,
  policyLastRevision: null,
  policyExternalConflict: false,
  policyQueuedExternalEvent: null,

  hydrateOverrides: (overrides) => {
    const normalized = canonicalizeOverrides(overrides);
    const isDirty = !canonicalEqual(get().policyDraft, get().policySaved);
    set(
      isDirty
        ? {
            policySaved: normalized,
            policyExternalConflict: true,
            policyLastApplyDiagnostics: null,
            overridesHydrated: true,
            overridesLoadError: null,
          }
        : {
            policySaved: normalized,
            policyDraft: normalized,
            policyExternalConflict: false,
            policyLastApplyDiagnostics: null,
            overridesHydrated: true,
            overridesLoadError: null,
          }
    );
  },

  loadPolicyWorkspace: async () => {
    const requestId = ++workspaceRequestId;
    set({ policyWorkspaceLoading: true, policyWorkspaceError: null });
    try {
      const workspace = await ipcGetPolicyWorkspace({
        rules: get().rules,
        profiles: get().profiles,
        activeProfileId: get().activeProfileId,
      });
      if (requestId !== workspaceRequestId) return;
      if (workspace) {
        set({
          policyWorkspace: workspace,
          policyWorkspaceLoading: false,
          policyWorkspaceError: null,
        });
      } else {
        set({ policyWorkspaceLoading: false });
      }
    } catch (err) {
      if (requestId !== workspaceRequestId) return;
      set({
        policyWorkspaceLoading: false,
        policyWorkspaceError: err instanceof Error ? err.message : String(err),
      });
    }
  },

  dispatchPolicyDraft: (cmd) => {
    if (overridesNotReady(get, false)) return;
    set((state) => {
      const nextDraft = applyDraftCommand(state.policyDraft, cmd);
      const nextSelected =
        cmd.type === "deletePolicy" && state.selectedPolicyId === cmd.id
          ? null
          : state.selectedPolicyId;
      const nextNewId =
        cmd.type === "createPolicy"
          ? cmd.policy.id
          : cmd.type === "deletePolicy" && state.newlyCreatedPolicyId === cmd.id
            ? null
            : state.newlyCreatedPolicyId;
      return {
        policyDraft: nextDraft,
        selectedPolicyId: nextSelected,
        newlyCreatedPolicyId: nextNewId,
        policyLastRuntimeError: null,
      };
    });
  },

  discardPolicyDraft: () => {
    if (overridesNotReady(get, false)) return;
    set((state) => ({
      policyDraft: state.policySaved,
      newlyCreatedPolicyId: null,
      policyLastApplyDiagnostics: null,
      policyLastRuntimeError: null,
      policyExternalConflict: false,
      selectedPolicyId:
        state.selectedPolicyId &&
        state.policySaved.policies.some((p) => p.id === state.selectedPolicyId)
          ? state.selectedPolicyId
          : null,
    }));
  },

  applyPolicyDraft: (options) => {
    if (overridesNotReady(get, true)) return Promise.resolve(null);
    return enqueueApply(async () => {
      if (overridesNotReady(get, true)) return null;
      const draft = canonicalizeOverrides(get().policyDraft);
      const hash = draftFingerprint(draft);
      set({
        policyApplyState: "applying",
        policyPendingApply: { draftHash: hash },
        policyLastRuntimeError: null,
      });
      try {
        const result = await ipcApplyOverrides(draft, "apply");
        if (!result) {
          set({ policyApplyState: "idle", policyPendingApply: null });
          return null;
        }

        if (!result.applied) {
          set({
            policyApplyState: "idle",
            policyPendingApply: null,
            policyLastApplyDiagnostics: result.diagnostics,
            policyLastRuntimeError: result.runtimeError ?? null,
          });
          if (result.runtimeError) {
            get().pushToast({
              title: i18n.t("policies.apply.failedTitle"),
              description: result.runtimeError.message,
              variant: "error",
            });
          }
          // Re-evaluate queued external event if any arrived during apply.
          const queued = get().policyQueuedExternalEvent;
          if (queued) {
            set({ policyQueuedExternalEvent: null });
            get().receiveOverridesUpdated(queued);
          }
          return result;
        }

        if (result.status) get().applyRuntimeStatus(result.status);
        const nextRevision =
          result.revision !== undefined && result.revision !== null
            ? Math.max(get().policyLastRevision ?? 0, result.revision)
            : get().policyLastRevision;

        // Keep edits the user made while the apply was in flight instead of discarding them.
        const currentDraft = get().policyDraft;
        const hasNewerEdits = !canonicalEqual(currentDraft, draft);
        const currentNewId = get().newlyCreatedPolicyId;

        set({
          policySaved: draft,
          policyDraft: hasNewerEdits ? currentDraft : draft,
          newlyCreatedPolicyId: hasNewerEdits ? currentNewId : null,
          policyApplyState: "idle",
          policyPendingApply: null,
          policyLastApplyDiagnostics: result.diagnostics,
          policyLastRuntimeError: null,
          policyLastRevision: nextRevision,
          policyExternalConflict: false,
        });

        const queued = get().policyQueuedExternalEvent;
        if (queued) {
          set({ policyQueuedExternalEvent: null });
          get().receiveOverridesUpdated(queued);
        }

        void get().syncMihomoData();
        void get().loadPolicyWorkspace();

        if (options?.selectInParent && get().coreRunning) {
          const { parentName, policyName } = options.selectInParent;
          const parentGroup = get().groups.find((g) => g.name === parentName);
          if (parentGroup && parentGroup.type.toLowerCase() === "selector") {
            void get().selectProxy(parentName, policyName);
          }
        }

        const enabledPolicies = draft.policies.filter((p) => p.enabled).length;
        const enabledRules = draft.rules.filter((r) => r.enabled).length;
        const hasWarnings = result.diagnostics.some((d) => d.severity === "warning");
        get().pushToast({
          title: i18n.t("policies.apply.appliedTitle"),
          description: i18n.t("policies.apply.appliedDescription", {
            policies: enabledPolicies,
            rules: enabledRules,
          }),
          variant: hasWarnings ? "warning" : "success",
        });
        return result;
      } catch (err) {
        set({ policyApplyState: "idle", policyPendingApply: null });
        showErrorToast(get().pushToast, i18n.t("policies.apply.failedTitle"), err);
        const queued = get().policyQueuedExternalEvent;
        if (queued) {
          set({ policyQueuedExternalEvent: null });
          get().receiveOverridesUpdated(queued);
        }
        throw err;
      }
    });
  },

  commitPolicyOverrides: (next, options) => {
    if (overridesNotReady(get, true)) return Promise.resolve(null);
    return enqueueApply(async () => {
      if (overridesNotReady(get, true)) return null;
      const current = get();
      const resolved = typeof next === "function" ? next(current) : next;
      const normalized = canonicalizeOverrides(resolved);
      const hash = draftFingerprint(normalized);
      set({
        policyApplyState: "applying",
        policyPendingApply: { draftHash: hash },
        policyLastRuntimeError: null,
      });
      try {
        const result = await ipcApplyOverrides(normalized, "policies");
        if (!result) {
          set({ policyApplyState: "idle", policyPendingApply: null });
          return null;
        }
        if (!result.applied) {
          set({
            policyApplyState: "idle",
            policyPendingApply: null,
            policyLastRuntimeError: result.runtimeError ?? null,
          });
          const firstError =
            result.runtimeError?.message ||
            result.diagnostics.find((d) => d.severity === "error")?.message;
          if (firstError) {
            get().pushToast({
              title: i18n.t("policies.apply.failedTitle"),
              description: firstError,
              variant: "error",
            });
          }
          drainQueuedExternalEvent(get, set);
          return result;
        }

        if (result.status) get().applyRuntimeStatus(result.status);
        const nextRevision =
          result.revision !== undefined && result.revision !== null
            ? Math.max(get().policyLastRevision ?? 0, result.revision)
            : get().policyLastRevision;
        const currentState = get();
        const rulesDirty = !canonicalEqual(currentState.policyDraft, currentState.policySaved);
        const validPolicyIds = new Set(normalized.policies.map((p) => p.id));
        let reconciledDraft: OverrideFileV2 = normalized;
        let nextConflict = false;
        if (rulesDirty) {
          const reconciled = reconcileDirtyDraftRules(
            currentState.policySaved.rules,
            normalized.rules,
            currentState.policyDraft.rules,
            validPolicyIds
          );
          reconciledDraft = {
            version: 2,
            policies: normalized.policies,
            rules: reconciled.rules,
          };
          nextConflict = reconciled.hasConflict || currentState.policyExternalConflict;
        }

        set({
          policySaved: normalized,
          policyDraft: reconciledDraft,
          policyApplyState: "idle",
          policyPendingApply: null,
          policyLastApplyDiagnostics: result.diagnostics,
          policyLastRuntimeError: null,
          policyLastRevision: nextRevision,
          policyExternalConflict: nextConflict,
          newlyCreatedPolicyId: null,
        });

        drainQueuedExternalEvent(get, set);

        void get().syncMihomoData();
        void get().loadPolicyWorkspace();

        if (!options?.silentSuccess) {
          const enabledPolicies = normalized.policies.filter((p) => p.enabled).length;
          const enabledRules = normalized.rules.filter((r) => r.enabled).length;
          get().pushToast({
            title: i18n.t("policies.apply.appliedTitle"),
            description: i18n.t("policies.apply.appliedDescription", {
              policies: enabledPolicies,
              rules: enabledRules,
            }),
            variant: "success",
          });
        }
        return result;
      } catch (err) {
        set({ policyApplyState: "idle", policyPendingApply: null });
        showErrorToast(get().pushToast, i18n.t("policies.apply.failedTitle"), err);
        drainQueuedExternalEvent(get, set);
        return null;
      }
    });
  },

  applyExternalOverrides: (next, source = "external") => {
    if (overridesNotReady(get, true)) {
      return Promise.reject(
        new Error(get().overridesLoadError ?? i18n.t("store.ui.loadBackendFailed"))
      );
    }
    return enqueueApply(async () => {
      if (overridesNotReady(get, true)) {
        throw new Error(get().overridesLoadError ?? i18n.t("store.ui.loadBackendFailed"));
      }
      const normalized = canonicalizeOverrides(next);
      const hash = draftFingerprint(normalized);
      set({
        policyApplyState: "applying",
        policyPendingApply: { draftHash: hash },
      });
      try {
        const result = await ipcApplyOverrides(normalized, source);
        if (!result) {
          set({ policyApplyState: "idle", policyPendingApply: null });
          return null;
        }
        if (!result.applied) {
          set({ policyApplyState: "idle", policyPendingApply: null });
          const errMsg =
            result.runtimeError?.message ||
            result.diagnostics.find((d) => d.severity === "error")?.message ||
            i18n.t("policies.apply.failedTitle");
          throw new Error(errMsg);
        }
        if (result.status) get().applyRuntimeStatus(result.status);
        const nextRevision =
          result.revision !== undefined && result.revision !== null
            ? Math.max(get().policyLastRevision ?? 0, result.revision)
            : get().policyLastRevision;
        const wasDirty = !canonicalEqual(get().policyDraft, get().policySaved);
        set({
          policySaved: normalized,
          ...(wasDirty
            ? { policyExternalConflict: true }
            : { policyDraft: normalized, policyExternalConflict: false }),
          policyApplyState: "idle",
          policyPendingApply: null,
          policyLastRevision: nextRevision,
          policyLastApplyDiagnostics: result.diagnostics,
          overridesHydrated: true,
          overridesLoadError: null,
        });
        void get().syncMihomoData();
        void get().loadPolicyWorkspace();
        return result;
      } catch (err) {
        set({ policyApplyState: "idle", policyPendingApply: null });
        showErrorToast(get().pushToast, i18n.t("policies.apply.failedTitle"), err);
        throw err;
      } finally {
        drainQueuedExternalEvent(get, set);
      }
    });
  },

  dismissMigrationReport: async () => {
    try {
      await ipcDismissMigrationReport();
      set((state) => ({
        policyWorkspace: state.policyWorkspace
          ? { ...state.policyWorkspace, migrationReport: null }
          : null,
      }));
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("policies.migration.dismissFailed"), err);
    }
  },

  openPolicy: (policyId) => {
    const state = get();
    const validId =
      policyId && state.policySaved.policies.some((p) => p.id === policyId) ? policyId : null;
    set({ selectedPolicyId: validId });
    state.setActivePage("policies");
  },

  setSelectedPolicyId: (selectedPolicyId) => set({ selectedPolicyId }),

  setPendingFocusRuleForPolicyId: (pendingFocusRuleForPolicyId) =>
    set({ pendingFocusRuleForPolicyId }),

  clearPolicyRuntimeError: () => set({ policyLastRuntimeError: null }),

  receiveOverridesUpdated: (event) => {
    const state = get();
    if (state.policyLastRevision !== null && event.revision <= state.policyLastRevision) {
      return;
    }

    if (state.policyApplyState === "applying") {
      if (
        !state.policyQueuedExternalEvent ||
        event.revision > state.policyQueuedExternalEvent.revision
      ) {
        set({ policyQueuedExternalEvent: event });
      }
      return;
    }

    const normalized = canonicalizeOverrides(event.overrides);
    const incomingHash = draftFingerprint(normalized);
    if (state.policyPendingApply && state.policyPendingApply.draftHash === incomingHash) {
      set({ policyLastRevision: event.revision, policyPendingApply: null });
      return;
    }

    const isDirty = !canonicalEqual(state.policyDraft, state.policySaved);
    if (!isDirty) {
      set({
        policySaved: normalized,
        policyDraft: normalized,
        policyLastRevision: event.revision,
        policyExternalConflict: false,
        newlyCreatedPolicyId: null,
        policyLastApplyDiagnostics: null,
        overridesHydrated: true,
        overridesLoadError: null,
      });
      void get().loadPolicyWorkspace();
    } else {
      set({
        policySaved: normalized,
        policyLastRevision: event.revision,
        policyExternalConflict: true,
        overridesHydrated: true,
        overridesLoadError: null,
      });
    }
  },

  resolveExternalConflict: (choice) => {
    if (choice === "reload") {
      set((state) => ({
        policyDraft: state.policySaved,
        policyExternalConflict: false,
        newlyCreatedPolicyId: null,
        policyLastApplyDiagnostics: null,
        policyLastRuntimeError: null,
      }));
      void get().loadPolicyWorkspace();
    } else {
      set({ policyExternalConflict: false });
    }
  },
});

export type PolicyDraftSliceContract = {
  policySaved: OverrideFileV2;
  policyDraft: OverrideFileV2;
  selectedPolicyId: string | null;
  newlyCreatedPolicyId: string | null;
  pendingFocusRuleForPolicyId: string | null;
  policyApplyState: "idle" | "applying";
  policyWorkspace: PolicyWorkspace | null;
  policyWorkspaceLoading: boolean;
  policyWorkspaceError: string | null;
  policyLastApplyDiagnostics: LocalizedDiagnostic[] | null;
  policyLastRuntimeError: ApplyRuntimeError | null;
  policyPendingApply: { draftHash: string } | null;
  policyLastRevision: number | null;
  policyExternalConflict: boolean;
  policyQueuedExternalEvent: OverridesUpdatedEvent | null;
};
