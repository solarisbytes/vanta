import type { StateCreator } from "zustand";
import i18n from "@/i18n";
import { showErrorToast } from "@/lib/toast";
import {
  activateProfile as ipcActivateProfile,
  cloneProfileToLocal as ipcCloneProfileToLocal,
  deleteProfile as ipcDeleteProfile,
  getCompositionDiagnostics as ipcGetCompositionDiagnostics,
  getSettings as ipcGetSettings,
  importProfileLocal as ipcImportProfileLocal,
  importProfileUrl as ipcImportProfileUrl,
  isTauriRuntime,
  listProfiles as ipcListProfiles,
  refreshProfile as ipcRefreshProfile,
  rollbackProfileToPrevious as ipcRollbackProfileToPrevious,
  saveProfileYaml as ipcSaveProfileYaml,
  updateComposition as ipcUpdateComposition,
  updateProfileMeta as ipcUpdateProfileMeta,
} from "@/services/tauri";
import type {
  AppSettings,
  GroupTargetRef,
  OverrideFileV2,
  Policy,
  ProfileComposition,
  ProfileMeta,
  ProfileGroupRef,
  TargetRef,
} from "@/types/vanta";
import type { AppState, PendingRepair, ProfileSliceState } from "../appState";
import { INITIAL_PROFILES } from "../demoData";

const DEV_INITIAL_COMPOSITION: ProfileComposition =
  import.meta.env.DEV && !isTauriRuntime()
    ? { sources: [{ profileId: "profile-1", mode: "full" }] }
    : { sources: [] };

let compositionRequestSeq = 0;

type BrokenRefs = {
  removed: Set<string>;
  nodesOnly: Set<string>;
};

function targetBroken(target: TargetRef, refs: BrokenRefs): boolean {
  if (target.kind === "profileDefault") return refs.removed.has(target.profileId);
  if (target.kind === "profileGroup") {
    return refs.removed.has(target.profileId) || refs.nodesOnly.has(target.profileId);
  }
  return false;
}

function groupTargetBroken(target: GroupTargetRef, refs: BrokenRefs): boolean {
  if (target.kind === "profileDefault") return refs.removed.has(target.profileId);
  if (target.kind === "profileGroup") {
    return refs.removed.has(target.profileId) || refs.nodesOnly.has(target.profileId);
  }
  return false;
}

function profileRefBroken(subRef: ProfileGroupRef, refs: BrokenRefs): boolean {
  if (subRef.kind === "profileDefault") return refs.removed.has(subRef.profileId);
  if (subRef.kind === "profileGroup") {
    return refs.removed.has(subRef.profileId) || refs.nodesOnly.has(subRef.profileId);
  }
  return false;
}

function compositionBrokenRefs(previous: ProfileComposition, next: ProfileComposition): BrokenRefs {
  const nextModes = new Map(next.sources.map((source) => [source.profileId, source.mode]));
  const removed = new Set<string>();
  const nodesOnly = new Set<string>();
  for (const source of previous.sources) {
    const nextMode = nextModes.get(source.profileId);
    if (!nextMode) removed.add(source.profileId);
    else if (source.mode === "full" && nextMode === "nodes-only") nodesOnly.add(source.profileId);
  }
  return { removed, nodesOnly };
}

function hasAffectedReferences(overrides: OverrideFileV2, refs: BrokenRefs): boolean {
  // Include disabled rules/policies so stale references are repaired before re-enabling.
  const ruleHit = overrides.rules.some((rule) => targetBroken(rule.target, refs));
  const policyHit = overrides.policies.some(
    (policy) =>
      (policy.placements ?? []).some((pl) => groupTargetBroken(pl.parent, refs)) ||
      (policy.mergedGroups ?? []).some((sub) => profileRefBroken(sub, refs))
  );
  return ruleHit || policyHit;
}

/** Repair broken references across both enabled and disabled policies so re-enabling stays clean. */
function repairOverrides(overrides: OverrideFileV2, refs: BrokenRefs): OverrideFileV2 {
  const repairPolicy = (policy: Policy): Policy => ({
    ...policy,
    mergedGroups: (policy.mergedGroups ?? []).filter((sub) => !profileRefBroken(sub, refs)),
    placements: (policy.placements ?? []).filter((pl) => !groupTargetBroken(pl.parent, refs)),
  });
  return {
    version: 2,
    policies: overrides.policies.map(repairPolicy),
    rules: overrides.rules.map((rule) => ({
      ...rule,
      target: targetBroken(rule.target, refs) ? { kind: "mainGroup" } : rule.target,
    })),
  };
}

function profileRefs(profileId: string): BrokenRefs {
  return { removed: new Set([profileId]), nodesOnly: new Set([profileId]) };
}

function compositionRepair(
  overrides: OverrideFileV2,
  previous: ProfileComposition,
  next: ProfileComposition
): PendingRepair | null {
  const refs = compositionBrokenRefs(previous, next);
  return hasAffectedReferences(overrides, refs) ? { kind: "composition", composition: next } : null;
}

export function resolveSettingsComposition(
  settings: Pick<AppSettings, "composition" | "activeProfileId">
): { composition: ProfileComposition; activeProfileId: string } {
  let composition: ProfileComposition;
  if (settings.composition && settings.composition.sources.length > 0) {
    composition = settings.composition;
  } else if (settings.activeProfileId) {
    composition = { sources: [{ profileId: settings.activeProfileId, mode: "full" }] };
  } else {
    composition = { sources: [] };
  }
  const activeProfileId = composition.sources[0]?.profileId ?? settings.activeProfileId ?? "";
  return { composition, activeProfileId };
}

export const createProfileSlice: StateCreator<AppState, [], [], ProfileSliceState> = (
  set,
  get
) => ({
  profiles: import.meta.env.DEV && !isTauriRuntime() ? INITIAL_PROFILES : [],
  activeProfileId: import.meta.env.DEV && !isTauriRuntime() ? "profile-1" : "",
  composition: DEV_INITIAL_COMPOSITION,
  compositionDiagnostics: null,
  pendingRepair: null,

  refreshCompositionDiagnostics: async () => {
    if (!isTauriRuntime()) return;
    try {
      const diagnostics = await ipcGetCompositionDiagnostics();
      if (diagnostics) set({ compositionDiagnostics: diagnostics });
    } catch {
      // Keep previous diagnostics on transient read failure.
    }
  },
  updateComposition: async (nextComposition) => {
    const reqId = ++compositionRequestSeq;
    const prevComposition = get().composition;
    const prevActiveId = get().activeProfileId;
    const primaryId = nextComposition.sources[0]?.profileId ?? "";
    set({ composition: nextComposition, activeProfileId: primaryId });
    try {
      const status = await ipcUpdateComposition(nextComposition);
      if (reqId !== compositionRequestSeq) return;
      if (status) get().applyRuntimeStatus(status);
      void get().syncMihomoData();
      void get().refreshCompositionDiagnostics();
      if (get().policyWorkspace) void get().loadPolicyWorkspace();
    } catch (err) {
      if (reqId !== compositionRequestSeq) return;
      const pendingRepair = compositionRepair(get().policySaved, prevComposition, nextComposition);
      set({
        composition: prevComposition,
        activeProfileId: prevActiveId,
        ...(pendingRepair ? { pendingRepair } : {}),
      });
      showErrorToast(get().pushToast, i18n.t("store.profiles.activateFailed"), err);
    }
  },
  activateProfile: async (id) => {
    const profile = get().profiles.find((p) => p.id === id);
    if (!profile) return;
    const reqId = ++compositionRequestSeq;
    const prev = get().activeProfileId;
    const prevComp = get().composition;
    const nextComp: ProfileComposition = { sources: [{ profileId: id, mode: "full" }] };
    set({ activeProfileId: id, composition: nextComp });
    try {
      const status = await ipcActivateProfile(id);
      if (reqId !== compositionRequestSeq) return;
      if (status) get().applyRuntimeStatus(status);
      void get().syncMihomoData();
      void get().refreshCompositionDiagnostics();
      if (get().policyWorkspace) void get().loadPolicyWorkspace();
      get().pushToast({
        title: i18n.t("store.profiles.activated"),
        description: i18n.t("store.profiles.activatedDescription", { name: profile.name }),
        variant: "success",
      });
    } catch (err) {
      if (reqId !== compositionRequestSeq) return;
      const pendingRepair = compositionRepair(get().policySaved, prevComp, nextComp);
      set({
        activeProfileId: prev,
        composition: prevComp,
        ...(pendingRepair ? { pendingRepair } : {}),
      });
      showErrorToast(get().pushToast, i18n.t("store.profiles.activateFailed"), err);
    }
  },
  addProfile: async (name, url, yaml, headers, fetchMode) => {
    try {
      if (isTauriRuntime()) {
        const created = url?.trim()
          ? await ipcImportProfileUrl(url.trim(), name.trim() || undefined, headers, fetchMode)
          : await ipcImportProfileLocal(
              name.trim() || i18n.t("store.profiles.localConfigName"),
              yaml?.trim() || "mixed-port: 7897\nmode: rule\nrules:\n  - MATCH,DIRECT\n"
            );
        if (created) {
          set((s) => {
            const wasEmpty = s.composition.sources.length === 0;
            const nextComp: ProfileComposition = wasEmpty
              ? { sources: [{ profileId: created.id, mode: "full" }] }
              : s.composition;
            return {
              profiles: [created, ...s.profiles],
              composition: nextComp,
              activeProfileId: nextComp.sources[0]?.profileId ?? "",
            };
          });
          void get().refreshCompositionDiagnostics();
          get().pushToast({
            title: i18n.t("store.profiles.imported"),
            description: created.name,
            variant: "success",
          });
          return { ok: true };
        }
        return { ok: false, error: i18n.t("store.profiles.createFailed") };
      }

      const id = `profile-${Date.now()}`;
      const next: ProfileMeta = {
        id,
        name:
          name.trim() ||
          i18n.t(
            url?.trim() ? "store.profiles.remoteConfigName" : "store.profiles.localConfigName"
          ),
        url: url?.trim() || undefined,
        headers: url?.trim() ? headers : undefined,
        fetchMode: url?.trim() ? (fetchMode ?? "auto") : undefined,
        type: url?.trim() ? "remote" : "local",
        updatedAt: Date.now(),
        usedBytes: url?.trim() ? 12.4 * 1024 * 1024 * 1024 : 0,
        totalBytes: url?.trim() ? 200 * 1024 * 1024 * 1024 : 0,
        expireAt: url?.trim() ? Date.now() + 1000 * 60 * 60 * 24 * 90 : undefined,
        nodeCount: url?.trim() ? 16 : 2,
        ruleCount: url?.trim() ? 420 : 12,
        yamlPreview:
          yaml?.trim() ||
          `mixed-port: 7897\nmode: rule\n# Imported ${url?.trim() ? "from remote URL" : "locally"}\n`,
      };
      set((s) => ({ profiles: [next, ...s.profiles] }));
      get().pushToast({
        title: i18n.t("store.profiles.configImported"),
        description: next.name,
        variant: "success",
      });
      return { ok: true };
    } catch (err) {
      const message = String(err);
      get().pushToast({
        title: i18n.t("store.profiles.importFailed"),
        description: message,
        variant: "error",
      });
      return { ok: false, error: message };
    }
  },
  cloneProfileToLocal: async (id) => {
    const source = get().profiles.find((p) => p.id === id);
    if (!source) return;
    try {
      if (isTauriRuntime()) {
        const cloned = await ipcCloneProfileToLocal(id);
        if (cloned) {
          set((s) => ({ profiles: [cloned, ...s.profiles] }));
          get().pushToast({
            title: i18n.t("store.profiles.savedAsLocal"),
            description: cloned.name,
            variant: "success",
          });
        }
        return;
      }

      const cloned: ProfileMeta = {
        ...source,
        id: `profile-${Date.now()}`,
        name: i18n.t("store.profiles.localCopyName", { name: source.name }),
        url: undefined,
        type: "local",
        usedBytes: 0,
        totalBytes: 0,
        expireAt: undefined,
        updatedAt: Date.now(),
      };
      set((s) => ({ profiles: [cloned, ...s.profiles] }));
      get().pushToast({
        title: i18n.t("store.profiles.savedAsLocal"),
        description: cloned.name,
        variant: "success",
      });
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.profiles.saveAsLocalFailed"), err);
    }
  },
  updateProfileMeta: async (id, name, url, headers, fetchMode) => {
    try {
      if (isTauriRuntime()) {
        const updated = await ipcUpdateProfileMeta(id, name, url, headers, fetchMode);
        if (updated) {
          set((s) => ({
            profiles: s.profiles.map((p) =>
              p.id === id ? { ...updated, yamlPreview: p.yamlPreview } : p
            ),
          }));
        }
      } else {
        set((s) => ({
          profiles: s.profiles.map((p) =>
            p.id === id
              ? {
                  ...p,
                  name: name.trim(),
                  url: p.type === "remote" ? url?.trim() : undefined,
                  headers: p.type === "remote" ? headers : undefined,
                  fetchMode: p.type === "remote" ? (fetchMode ?? p.fetchMode ?? "auto") : undefined,
                }
              : p
          ),
        }));
      }
      get().pushToast({ title: i18n.t("store.profiles.metaUpdated"), variant: "success" });
      return { ok: true };
    } catch (err) {
      const message = String(err);
      get().pushToast({
        title: i18n.t("store.profiles.metaUpdateFailed"),
        description: message,
        variant: "error",
      });
      return { ok: false, error: message };
    }
  },
  refreshProfile: async (id) => {
    const profile = get().profiles.find((p) => p.id === id);
    if (!profile) return;
    try {
      if (isTauriRuntime()) {
        const updated = await ipcRefreshProfile(id);
        if (updated) {
          set((s) => ({
            profiles: s.profiles.map((p) => (p.id === id ? updated : p)),
          }));
          if (get().composition.sources.some((source) => source.profileId === id)) {
            void get().syncMihomoData();
            void get().refreshCompositionDiagnostics();
          }
        }
      } else {
        set((s) => ({
          profiles: s.profiles.map((p) => (p.id === id ? { ...p, updatedAt: Date.now() } : p)),
        }));
      }
      get().pushToast({
        title: i18n.t("store.profiles.refreshed"),
        description: profile.name,
        variant: "success",
      });
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.profiles.refreshFailed"), err);
    }
  },
  rollbackProfile: async (id, disableAutoUpdate) => {
    const profile = get().profiles.find((p) => p.id === id);
    if (!profile) return false;
    try {
      if (isTauriRuntime()) {
        const updated = await ipcRollbackProfileToPrevious(id, disableAutoUpdate);
        if (updated) {
          set((s) => ({
            profiles: s.profiles.map((p) => (p.id === id ? updated : p)),
            autoUpdateProfiles: disableAutoUpdate ? false : s.autoUpdateProfiles,
          }));
          if (get().composition.sources.some((source) => source.profileId === id)) {
            void get().syncMihomoData();
            void get().refreshCompositionDiagnostics();
          }
        }
      } else {
        set((s) => ({
          profiles: s.profiles.map((p) => (p.id === id ? { ...p, hasPreviousVersion: false } : p)),
          autoUpdateProfiles: disableAutoUpdate ? false : s.autoUpdateProfiles,
        }));
      }
      get().pushToast({
        title: i18n.t("store.profiles.rolledBack"),
        description: profile.name,
        variant: "success",
      });
      return true;
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.profiles.rollbackFailed"), err);
      return false;
    }
  },
  reloadProfiles: async () => {
    if (!isTauriRuntime()) return;
    const [profilesResult, settingsResult] = await Promise.allSettled([
      ipcListProfiles(),
      ipcGetSettings(),
    ]);
    const profiles = profilesResult.status === "fulfilled" ? profilesResult.value : null;
    const settings = settingsResult.status === "fulfilled" ? settingsResult.value : null;
    const patch: Partial<ProfileSliceState> = {};
    if (profiles) {
      patch.profiles = profiles;
    }
    if (settings) {
      const { composition, activeProfileId } = resolveSettingsComposition(settings);
      patch.composition = composition;
      patch.activeProfileId = activeProfileId;
    }
    if (Object.keys(patch).length > 0) {
      set(patch);
    }
    if (profiles || settings) {
      void get().refreshCompositionDiagnostics();
    }
  },
  deleteProfile: async (id) => {
    try {
      await ipcDeleteProfile(id);
      set((s) => {
        const remaining = s.profiles.filter((p) => p.id !== id);
        const nextSources = s.composition.sources.filter((source) => source.profileId !== id);
        return {
          profiles: remaining,
          composition: { sources: nextSources },
          activeProfileId: nextSources[0]?.profileId ?? "",
        };
      });
      void get().refreshCompositionDiagnostics();
      get().pushToast({ title: i18n.t("store.profiles.deleted") });
    } catch (err) {
      if (hasAffectedReferences(get().policySaved, profileRefs(id))) {
        set({ pendingRepair: { kind: "delete", id } });
      }
      showErrorToast(get().pushToast, i18n.t("store.profiles.deleteFailed"), err);
    }
  },
  confirmRepair: async () => {
    const pending = get().pendingRepair;
    if (!pending) return;
    set({ pendingRepair: null });
    const overrides = get().policySaved;
    const refs =
      pending.kind === "composition"
        ? compositionBrokenRefs(get().composition, pending.composition)
        : profileRefs(pending.id);
    if (hasAffectedReferences(overrides, refs)) {
      try {
        await get().applyExternalOverrides(repairOverrides(overrides, refs), "repair");
      } catch {
        // `applyExternalOverrides` already displays an error toast.
        return;
      }
    }
    if (pending.kind === "composition") {
      await get().updateComposition(pending.composition);
    } else {
      await get().deleteProfile(pending.id);
    }
  },
  cancelRepair: () => set({ pendingRepair: null }),
  updateProfileYaml: async (id, yaml) => {
    try {
      if (isTauriRuntime()) {
        const updated = await ipcSaveProfileYaml(id, yaml);
        if (updated) {
          set((s) => ({
            profiles: s.profiles.map((p) => (p.id === id ? updated : p)),
          }));
          if (get().composition.sources.some((source) => source.profileId === id)) {
            void get().syncMihomoData();
            void get().refreshCompositionDiagnostics();
          }
        }
      } else {
        set((s) => ({
          profiles: s.profiles.map((p) =>
            p.id === id ? { ...p, yamlPreview: yaml, updatedAt: Date.now() } : p
          ),
        }));
      }
      get().pushToast({ title: i18n.t("store.profiles.yamlSaved"), variant: "success" });
      return true;
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.profiles.yamlSaveFailed"), err);
      return false;
    }
  },
});
