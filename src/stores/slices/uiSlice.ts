import { DEFAULT_DELAY_TEST_URL } from "@/lib/defaults";
import type { StateCreator } from "zustand";
import i18n from "@/i18n";
import { createUniqueId } from "@/lib/format";
import { showErrorToast } from "@/lib/toast";
import {
  getAppUpdateStatus as ipcGetAppUpdateStatus,
  getCoreUpdateStatus as ipcGetCoreUpdateStatus,
  getGeodataStatus as ipcGetGeodataStatus,
  getOverrides as ipcGetOverrides,
  getRecentLogs as ipcGetRecentLogs,
  getRuntimeStatus as ipcGetRuntimeStatus,
  getSettings as ipcGetSettings,
  getUiState as ipcGetUiState,
  isTauriRuntime,
  listProfiles as ipcListProfiles,
} from "@/services/tauri";
import type { UiState, UiStatePatch } from "@/types/vanta";
import type { AppState, UiSliceState } from "../appState";
import { logDeduplicationKey, logEntryFromRecord } from "../logRecords";
import { resolveSettingsComposition } from "./profileSlice";
import {
  flushUiStatePatch,
  INITIAL_UI_STATE,
  persistUiStateDebounced,
  UI_STATE_STORAGE_KEY,
  VALID_LANGUAGES,
  VALID_PAGES,
  VALID_THEMES,
} from "../uiPersistence";

const EMPTY_ADD_PROFILE_MODAL: UiSliceState["addProfileModal"] = {
  open: false,
  initialDeepLink: null,
  initialImportPreview: null,
};

function errorMessage(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

let overridesRetrySeq = 0;

export const createUiSlice: StateCreator<AppState, [], [], UiSliceState> = (set, get) => {
  const getUiStateSnapshot = (): UiState => {
    const { theme, language, sidebarCollapsed, activePage, onboardingCompleted } = get();
    return { theme, language, sidebarCollapsed, activePage, onboardingCompleted };
  };

  const persistUiState = (patch: UiStatePatch) => {
    persistUiStateDebounced(patch, getUiStateSnapshot());
  };

  return {
    activePage: INITIAL_UI_STATE.activePage,
    settingsSectionFocus: null,
    sidebarCollapsed: INITIAL_UI_STATE.sidebarCollapsed,
    onboardingCompleted: INITIAL_UI_STATE.onboardingCompleted,
    onboardingOpen: false,
    commandOpen: false,
    targetDiagnostics: { open: false, target: "", probeNode: null },
    addProfileModal: EMPTY_ADD_PROFILE_MODAL,
    theme: INITIAL_UI_STATE.theme,
    language: INITIAL_UI_STATE.language,
    hydrated: false,
    profilesHydrated: false,
    overridesHydrated: false,
    overridesLoadError: null,
    toasts: [],

    hydrateFromBackend: async () => {
      if (!isTauriRuntime()) {
        const appUpdate = await ipcGetAppUpdateStatus();
        // The plain-browser Vite dev demo has no backend to load from; treat the
        // empty overrides as ready only in DEV. A production web bundle cannot
        // reach the desktop backend, so keep policy editing blocked and say why.
        const demoBrowser = import.meta.env.DEV;
        set({
          appUpdateStatus: appUpdate,
          hydrated: true,
          profilesHydrated: true,
          overridesHydrated: demoBrowser,
          overridesLoadError: demoBrowser ? null : i18n.t("rules.test.unavailable"),
        });
        return;
      }
      try {
        // Hydrate each resource independently so one failing IPC call cannot leave
        // the whole UI stuck on a blank screen.
        const settled = await Promise.allSettled([
          ipcGetRuntimeStatus(),
          ipcGetSettings(),
          ipcGetUiState(),
          ipcListProfiles(),
          ipcGetOverrides(),
          ipcGetGeodataStatus(),
          ipcGetCoreUpdateStatus(),
          ipcGetAppUpdateStatus(),
          ipcGetRecentLogs(500),
        ]);
        const pick = <T>(result: PromiseSettledResult<T>): T | null =>
          result.status === "fulfilled" ? result.value : null;
        const status = pick(settled[0]);
        const settings = pick(settled[1]);
        const uiState = pick(settled[2]);
        const profiles = pick(settled[3]);
        const overridesResult = settled[4];
        const geodata = pick(settled[5]);
        const coreUpdate = pick(settled[6]);
        const appUpdate = pick(settled[7]);
        const storedLogs = pick(settled[8]);
        const failed = settled.filter(
          (result): result is PromiseRejectedResult => result.status === "rejected"
        );
        if (failed.length > 0) {
          showErrorToast(get().pushToast, i18n.t("store.ui.loadBackendFailed"), failed[0].reason);
        }
        if (uiState) {
          set({
            theme: VALID_THEMES.has(uiState.theme) ? uiState.theme : get().theme,
            language:
              uiState.language && VALID_LANGUAGES.has(uiState.language)
                ? uiState.language
                : get().language,
            sidebarCollapsed: uiState.sidebarCollapsed,
            activePage: VALID_PAGES.has(uiState.activePage) ? uiState.activePage : get().activePage,
            onboardingCompleted:
              typeof uiState.onboardingCompleted === "boolean"
                ? uiState.onboardingCompleted
                : get().onboardingCompleted,
          });
          try {
            window.localStorage.setItem(UI_STATE_STORAGE_KEY, JSON.stringify(uiState));
          } catch {
            // Ignore storage errors
          }
        }
        if (settings) {
          const { composition, activeProfileId } = resolveSettingsComposition(settings);
          set({
            mixedPort: settings.mixedPort,
            allowLan: settings.allowLan,
            ipv6: settings.ipv6 ?? false,
            desiredMode: settings.mode,
            tunEnabled: settings.tunEnabled,
            leakProtectionEnabled: settings.leakProtectionEnabled,
            leakProtectionStrict: settings.leakProtectionStrict ?? false,
            controllerPort: settings.controllerPort,
            bypassList: settings.bypassList,
            autostart: settings.autostart,
            silentStart: settings.silentStart,
            traySpeed: settings.traySpeed ?? false,
            findProcessMode: settings.findProcessMode ?? "strict",
            activeProfileId,
            composition,
            filterInfoNodes: settings.filterInfoNodes ?? true,
            infoNodeBlocklist: settings.infoNodeBlocklist ?? [],
            autoTestOnStartup: settings.autoTestOnStartup ?? true,
            autoTestOnEnter: settings.autoTestOnEnter ?? true,
            autoTestIntervalMin: settings.autoTestIntervalMin ?? 60,
            autoUpdateProfiles: settings.autoUpdateProfiles ?? true,
            profileUpdateIntervalHours: settings.profileUpdateIntervalHours ?? 12,
            geodataAutoUpdate: settings.geodataAutoUpdate ?? true,
            geodataUpdateIntervalHours: settings.geodataUpdateIntervalHours ?? 24,
            coreAutoUpdate: settings.coreAutoUpdate ?? true,
            coreUpdateIntervalHours: settings.coreUpdateIntervalHours ?? 24,
            remoteRulesAutoUpdate: settings.remoteRulesAutoUpdate ?? true,
            remoteRulesUpdateIntervalHours: settings.remoteRulesUpdateIntervalHours ?? 24,
            appAutoCheck: settings.appAutoCheck ?? true,
            appAutoCheckIntervalHours: settings.appAutoCheckIntervalHours ?? 24,
            logRetentionDays: settings.logRetentionDays ?? 7,
            coreLogLevel: settings.coreLogLevel ?? "warning",
            autoSelectFastest: settings.autoSelectFastest ?? false,
            autoFailoverEnabled: settings.autoFailoverEnabled ?? false,
            tunDnsPolicy: settings.tunDnsPolicy ?? "leak_safe",
            tunDnsNameservers:
              settings.tunDnsNameservers ?? "https://1.1.1.1/dns-query, https://8.8.8.8/dns-query",
            tunStack: settings.tunStack ?? "mixed",
            tunStrictRoute: settings.tunStrictRoute ?? true,
            bypassEntries: settings.bypassEntries ?? [],
            delayTestUrl: settings.delayTestUrl ?? DEFAULT_DELAY_TEST_URL,
            pinnedTrayGroups: settings.pinnedTrayGroups ?? [],
            globalShortcuts: settings.globalShortcuts ?? {
              toggleSystemProxy: null,
              toggleTun: null,
              cycleMode: null,
              toggleWindow: null,
            },
          });
        }
        // Apply runtime status AFTER settings so observed OS/core state wins over persisted intent
        if (status) get().applyRuntimeStatus(status);
        if (profiles !== null) {
          set({ profiles, profilesHydrated: true });
        } else {
          set({ profilesHydrated: false });
        }
        if (overridesResult.status === "fulfilled") {
          // A null payload in the desktop runtime means "no overrides file yet":
          // that is an authoritative empty state, not a load failure.
          if (overridesResult.value) get().hydrateOverrides(overridesResult.value);
          else set({ overridesHydrated: true, overridesLoadError: null });
        } else {
          // Never let a failed load look like an empty overrides file: policy
          // edits/apply stay blocked until an explicit retry succeeds.
          set({
            overridesHydrated: false,
            overridesLoadError: errorMessage(overridesResult.reason),
          });
        }
        if (geodata) set({ geodataStatus: geodata });
        if (coreUpdate) set({ coreUpdateStatus: coreUpdate });
        if (appUpdate) set({ appUpdateStatus: appUpdate });
        if (storedLogs?.length) {
          set((s) => {
            const liveKeys = new Set(s.logs.map(logDeduplicationKey));
            const older = storedLogs
              .slice()
              .reverse()
              .map(logEntryFromRecord)
              .filter((entry) => !liveKeys.has(logDeduplicationKey(entry)));
            return { logs: [...s.logs, ...older].slice(0, 500) };
          });
        }
        if (get().coreRunning) {
          void get().syncMihomoData();
        }
        void get().refreshCompositionDiagnostics();
      } catch (err) {
        showErrorToast(get().pushToast, i18n.t("store.ui.loadBackendFailed"), err);
      } finally {
        set({ hydrated: true });
      }
    },
    retryHydrateOverrides: async () => {
      const seq = ++overridesRetrySeq;
      if (!isTauriRuntime()) {
        if (import.meta.env.DEV) {
          set({ overridesHydrated: true, overridesLoadError: null });
        } else {
          const message = i18n.t("rules.test.unavailable");
          set({ overridesHydrated: false, overridesLoadError: message });
          get().pushToast({ title: message, variant: "error" });
        }
        return;
      }
      try {
        const overrides = await ipcGetOverrides();
        if (seq !== overridesRetrySeq) return;
        if (overrides) get().hydrateOverrides(overrides);
        else set({ overridesHydrated: true, overridesLoadError: null });
      } catch (err) {
        if (seq !== overridesRetrySeq) return;
        set({ overridesHydrated: false, overridesLoadError: errorMessage(err) });
        showErrorToast(get().pushToast, i18n.t("store.ui.loadBackendFailed"), err);
      }
    },
    setActivePage: (activePage) => {
      set({ activePage });
      persistUiState({ activePage });
    },
    openSettingsSection: (section) => {
      set({ settingsSectionFocus: section });
      get().setActivePage("settings");
    },
    clearSettingsSectionFocus: () => set({ settingsSectionFocus: null }),
    toggleSidebar: () => {
      const next = !get().sidebarCollapsed;
      set({ sidebarCollapsed: next });
      persistUiState({ sidebarCollapsed: next });
    },
    setOnboardingOpen: (onboardingOpen) => set({ onboardingOpen }),
    setOnboardingCompleted: (onboardingCompleted) => {
      set({ onboardingCompleted });
      if (typeof window !== "undefined") {
        try {
          window.localStorage.setItem(UI_STATE_STORAGE_KEY, JSON.stringify(getUiStateSnapshot()));
        } catch {}
      }
      void flushUiStatePatch({ onboardingCompleted });
    },
    setCommandOpen: (commandOpen) => set({ commandOpen }),
    openTargetDiagnostics: (target = "", probeNode = null) =>
      set({ targetDiagnostics: { open: true, target, probeNode } }),
    closeTargetDiagnostics: () =>
      set((s) => ({ targetDiagnostics: { ...s.targetDiagnostics, open: false } })),
    openAddProfileModal: (options) =>
      set({
        addProfileModal: {
          open: true,
          initialDeepLink: options?.initialDeepLink ?? null,
          initialImportPreview: options?.initialImportPreview ?? null,
        },
      }),
    closeAddProfileModal: () => set({ addProfileModal: EMPTY_ADD_PROFILE_MODAL }),
    setTheme: (theme) => {
      set({ theme });
      persistUiState({ theme });
    },
    setLanguage: (language) => {
      set({ language, policyLastApplyDiagnostics: null });
      persistUiState({ language });
      // Flush the language patch before refetching the workspace so Rust-localized
      // diagnostics & migration report are generated in the new language.
      if (get().policyWorkspace) {
        void flushUiStatePatch({ language }).then(() => get().loadPolicyWorkspace());
      }
    },
    pushToast: (toast) => {
      const id = createUniqueId("toast");
      set((s) => ({ toasts: [...s.toasts.slice(-3), { ...toast, id }] }));
      window.setTimeout(() => {
        get().dismissToast(id);
      }, 3000);
    },
    dismissToast: (id) => {
      set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }));
    },
  };
};
