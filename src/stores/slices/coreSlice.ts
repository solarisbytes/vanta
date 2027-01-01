import type { StateCreator } from "zustand";
import { desktopActionAvailable } from "@/stores/runtimeGuards";
import i18n from "@/i18n";
import { DEFAULT_DELAY_TEST_URL } from "@/lib/defaults";
import { showErrorToast } from "@/lib/toast";
import {
  checkAppUpdate as ipcCheckAppUpdate,
  getRuntimeStatus as ipcGetRuntimeStatus,
  importLocalGeodata as ipcImportLocalGeodata,
  installService as ipcInstallService,
  installAppUpdate as ipcInstallAppUpdate,
  isTauriRuntime,
  restartApp as ipcRestartApp,
  restartCore as ipcRestartCore,
  saveSettings as ipcSaveSettings,
  startCore as ipcStartCore,
  stopCore as ipcStopCore,
  syncLeakProtection,
  syncLeakProtectionStrict,
  syncProxyMode,
  syncSystemProxy,
  syncTunEnabled,
  uninstallService as ipcUninstallService,
  updateCore as ipcUpdateCore,
  updateGeodata as ipcUpdateGeodata,
} from "@/services/tauri";
import type { SettingsPatch } from "@/types/vanta";
import { proxyModeLabel } from "@/lib/proxyModes";
import type { AppState, CoreSliceState } from "../appState";
import { emptyMemoryHistory } from "../memoryHistory";

function serviceReady(state: AppState): boolean {
  return (
    state.serviceInstalled &&
    state.serviceRunning &&
    state.serviceCompatible &&
    !state.serviceCoreOutdated
  );
}

// Track the newest updateSettings request per field so a slow failure from an
// older request cannot roll back a newer optimistic value for the same field.
let settingsRequestSeq = 0;
const latestSettingsRequestByField = new Map<string, number>();
let modeRequestSeq = 0;
let systemProxyRequestSeq = 0;
let tunRequestSeq = 0;
let leakProtectionRequestSeq = 0;
let leakProtectionStrictRequestSeq = 0;

async function resyncOrRollback(
  get: () => AppState,
  set: (partial: Partial<AppState>) => void,
  rollback: Partial<AppState>
): Promise<void> {
  const status = await ipcGetRuntimeStatus().catch(() => null);
  if (status) {
    get().applyRuntimeStatus(status);
    return;
  }
  set(rollback);
}

export const createCoreSlice: StateCreator<AppState, [], [], CoreSliceState> = (set, get) => ({
  coreRunning: !isTauriRuntime() && import.meta.env.DEV,
  coreStartedAt:
    !isTauriRuntime() && import.meta.env.DEV ? Date.now() - 1000 * (14 * 60 + 32) : null,
  coreVersion:
    !isTauriRuntime() && import.meta.env.DEV
      ? "Mihomo v1.19.2 (Preview)"
      : i18n.t("store.core.detectingVersion"),
  binaryFound: true,
  lastError: null,
  storageWarning: null,
  mode: "rule",
  desiredMode: "rule",
  systemProxy: !isTauriRuntime() && import.meta.env.DEV,
  desiredSystemProxy: !isTauriRuntime() && import.meta.env.DEV,
  tunEnabled: false,
  tunSupported: true,
  leakProtectionEnabled: false,
  leakProtectionStrict: false,
  serviceInstalled: false,
  serviceRunning: false,
  serviceVersion: null,
  serviceCompatible: true,
  serviceCoreOutdated: false,
  serviceBusy: false,
  mixedPort: 7897,
  allowLan: false,
  ipv6: false,
  controllerPort: 9097,
  controllerAddr: "127.0.0.1:9097",
  bypassList: "127.0.0.1, localhost, *.local, 192.168.0.0/16, 10.0.0.0/8",
  filterInfoNodes: true,
  infoNodeBlocklist: [],
  autostart: false,
  silentStart: false,
  traySpeed: false,
  findProcessMode: "strict",
  autoTestOnStartup: true,
  autoTestOnEnter: true,
  autoTestIntervalMin: 60,
  autoUpdateProfiles: true,
  profileUpdateIntervalHours: 12,
  geodataAutoUpdate: true,
  geodataUpdateIntervalHours: 24,
  coreAutoUpdate: true,
  coreUpdateIntervalHours: 24,
  remoteRulesAutoUpdate: true,
  remoteRulesUpdateIntervalHours: 24,
  appAutoCheck: true,
  appAutoCheckIntervalHours: 24,
  logRetentionDays: 7,
  coreLogLevel: "warning",
  autoSelectFastest: false,
  autoFailoverEnabled: false,
  tunDnsPolicy: "leak_safe",
  tunDnsNameservers: "https://1.1.1.1/dns-query, https://8.8.8.8/dns-query",
  tunStack: "mixed",
  tunStrictRoute: true,
  bypassEntries: [],
  delayTestUrl: DEFAULT_DELAY_TEST_URL,
  pinnedTrayGroups: [],
  globalShortcuts: {
    toggleSystemProxy: null,
    toggleTun: null,
    cycleMode: null,
    toggleWindow: null,
  },
  geodataStatus: null,
  geodataUpdating: false,
  geodataImporting: false,
  coreUpdateStatus: null,
  coreUpdating: false,
  appUpdateStatus: null,
  appUpdateChecking: false,
  appUpdateInstalling: false,
  appUpdateProgress: null,

  applyRuntimeStatus: (status) => {
    const previous = get();
    const prevWarning = previous.storageWarning;
    const prevServiceOutdated =
      previous.serviceInstalled && previous.tunSupported && !previous.serviceCompatible;
    const nextWarning = status.storageWarning ?? null;
    const nextServiceCompatible = status.serviceCompatible ?? true;
    const nextServiceOutdated =
      status.serviceInstalled && status.tunSupported && !nextServiceCompatible;
    const nextCoreStartedAt = status.coreStartedAt ?? null;
    // Drop the previous core session's memory samples when the core stops, starts,
    // or restarts, so the sparkline never bridges two processes.
    const memorySessionChanged =
      status.coreRunning !== previous.coreRunning || nextCoreStartedAt !== previous.coreStartedAt;
    set({
      coreRunning: status.coreRunning,
      coreStartedAt: nextCoreStartedAt,
      ...(memorySessionChanged ? { memoryBytes: 0, memoryHistory: emptyMemoryHistory() } : {}),
      coreVersion: status.coreVersion,
      binaryFound: status.binaryFound,
      lastError: status.lastError ?? null,
      storageWarning: nextWarning,
      mode: status.observedMode,
      desiredMode: status.desiredMode ?? status.observedMode,
      systemProxy: status.systemProxy,
      desiredSystemProxy: status.desiredSystemProxy ?? status.systemProxy,
      tunEnabled: status.tunEnabled,
      tunSupported: status.tunSupported ?? true,
      leakProtectionEnabled: status.leakProtectionEnabled,
      serviceInstalled: status.serviceInstalled,
      serviceRunning: status.serviceRunning,
      serviceVersion: status.serviceVersion ?? null,
      serviceCompatible: nextServiceCompatible,
      serviceCoreOutdated: status.serviceCoreOutdated ?? false,
      mixedPort: status.mixedPort,
      controllerAddr: status.controllerAddr,
    });
    if (nextWarning && nextWarning !== prevWarning) {
      get().pushToast({
        title: i18n.t("store.core.configRestoredTitle"),
        description: nextWarning,
        variant: "error",
      });
    }
    // Surface an outdated service daemon once so TUN startup failures (which
    // reject reusing an old protocol version) point users to the reinstall action.
    if (nextServiceOutdated && !prevServiceOutdated) {
      get().pushToast({
        title: i18n.t("store.core.serviceOutdatedTitle"),
        description: i18n.t("store.core.serviceOutdatedDescription"),
        variant: "warning",
      });
    }
  },
  setMode: async (mode) => {
    if (!desktopActionAvailable(get)) return;
    const seq = ++modeRequestSeq;
    const prev = get().mode;
    set({ mode });
    try {
      const status = await syncProxyMode(mode);
      if (seq !== modeRequestSeq) return;
      if (status) get().applyRuntimeStatus(status);
      get().pushToast({
        title: i18n.t("store.core.modeSwitched", { mode: proxyModeLabel(mode) }),
        variant: "success",
      });
    } catch (err) {
      if (seq !== modeRequestSeq) return;
      await resyncOrRollback(get, set, { mode: prev });
      showErrorToast(get().pushToast, i18n.t("store.core.modeSwitchFailed"), err);
    }
  },
  toggleSystemProxy: async (next) => {
    if (!desktopActionAvailable(get)) return;
    const seq = ++systemProxyRequestSeq;
    const prev = get().systemProxy;
    const enabled = next ?? !prev;
    // The backend re-applies even when the saved intent already matches, so
    // toggling again recovers when the OS proxy drifted away.
    set({ systemProxy: enabled });
    try {
      const status = await syncSystemProxy(enabled);
      if (seq !== systemProxyRequestSeq) return;
      if (status) get().applyRuntimeStatus(status);
      get().pushToast({
        title: enabled
          ? i18n.t("store.core.systemProxyEnabled")
          : i18n.t("store.core.systemProxyDisabled"),
        description: enabled
          ? i18n.t("store.core.systemProxyEnabledDescription", { port: get().mixedPort })
          : i18n.t("store.core.systemProxyDisabledDescription"),
        variant: enabled ? "success" : "default",
      });
    } catch (err) {
      if (seq !== systemProxyRequestSeq) return;
      await resyncOrRollback(get, set, { systemProxy: prev });
      showErrorToast(get().pushToast, i18n.t("store.core.systemProxyToggleFailed"), err);
    }
  },
  toggleTun: async (next) => {
    if (!desktopActionAvailable(get)) return;
    const currentTun = get().tunEnabled;
    const enabled = next ?? !currentTun;

    if (enabled && isTauriRuntime() && !serviceReady(get())) {
      const installed = await get().installService();
      if (!installed) {
        return;
      }
    }

    const seq = ++tunRequestSeq;
    const prev = get().tunEnabled;
    const prevLeakProtection = get().leakProtectionEnabled;
    set(enabled ? { tunEnabled: true } : { tunEnabled: false, leakProtectionEnabled: false });
    try {
      const status = await syncTunEnabled(enabled);
      if (seq !== tunRequestSeq) return;
      if (status) get().applyRuntimeStatus(status);
      void get().syncMihomoData();
      get().pushToast({
        title: enabled ? i18n.t("store.core.tunEnabled") : i18n.t("store.core.tunDisabled"),
        variant: enabled ? "success" : "default",
      });
    } catch (err) {
      if (seq !== tunRequestSeq) return;
      await resyncOrRollback(get, set, {
        tunEnabled: prev,
        leakProtectionEnabled: prevLeakProtection,
      });
      showErrorToast(get().pushToast, i18n.t("store.core.tunToggleFailed"), err);
    }
  },
  toggleLeakProtection: async (next) => {
    if (!desktopActionAvailable(get)) return;
    const currentEnabled = get().leakProtectionEnabled;
    const enabled = next ?? !currentEnabled;
    if (enabled === currentEnabled) return;

    if (enabled && isTauriRuntime() && !serviceReady(get())) {
      const installed = await get().installService();
      if (!installed) return;
    }

    const seq = ++leakProtectionRequestSeq;
    const prevEnabled = get().leakProtectionEnabled;
    const prevTun = get().tunEnabled;
    // Leak protection always runs over the full-tunnel TUN path; disabling it
    // leaves TUN mode untouched so the user keeps plain TUN unless they turn it off.
    set(
      enabled ? { leakProtectionEnabled: true, tunEnabled: true } : { leakProtectionEnabled: false }
    );
    try {
      const status = await syncLeakProtection(enabled);
      if (seq !== leakProtectionRequestSeq) return;
      if (status) get().applyRuntimeStatus(status);
      void get().syncMihomoData();
      get().pushToast({
        title: enabled
          ? i18n.t("store.core.leakProtectionEnabled")
          : i18n.t("store.core.leakProtectionDisabled"),
        description: enabled
          ? i18n.t("store.core.leakProtectionEnabledDescription")
          : i18n.t("store.core.leakProtectionDisabledDescription"),
        variant: enabled ? "success" : "default",
      });
    } catch (err) {
      if (seq !== leakProtectionRequestSeq) return;
      await resyncOrRollback(get, set, {
        leakProtectionEnabled: prevEnabled,
        tunEnabled: prevTun,
      });
      showErrorToast(get().pushToast, i18n.t("store.core.leakProtectionToggleFailed"), err);
    }
  },
  toggleLeakProtectionStrict: async (next) => {
    if (!desktopActionAvailable(get)) return;
    const prev = get().leakProtectionStrict;
    const strict = next ?? !prev;
    if (strict === prev || !get().leakProtectionEnabled) return;
    const seq = ++leakProtectionStrictRequestSeq;
    set({ leakProtectionStrict: strict });
    try {
      const status = await syncLeakProtectionStrict(strict);
      if (seq !== leakProtectionStrictRequestSeq) return;
      if (status) get().applyRuntimeStatus(status);
      get().pushToast({
        title: strict
          ? i18n.t("store.core.leakProtectionStrictEnabled")
          : i18n.t("store.core.leakProtectionStrictDisabled"),
        variant: "success",
      });
    } catch (err) {
      if (seq !== leakProtectionStrictRequestSeq) return;
      set({ leakProtectionStrict: prev });
      showErrorToast(get().pushToast, i18n.t("store.core.leakProtectionStrictToggleFailed"), err);
    }
  },
  installService: async () => {
    if (!desktopActionAvailable(get)) return false;
    if (!isTauriRuntime()) {
      set({ serviceInstalled: true, serviceRunning: true, serviceCoreOutdated: false });
      return true;
    }
    if (get().serviceBusy) return false;
    set({ serviceBusy: true });
    try {
      const status = await ipcInstallService();
      if (status) get().applyRuntimeStatus(status);
      get().pushToast({
        title: i18n.t("store.core.serviceInstalled"),
        variant: "success",
      });
      return true;
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.core.serviceInstallFailed"), err);
      return false;
    } finally {
      set({ serviceBusy: false });
    }
  },
  uninstallService: async () => {
    if (!desktopActionAvailable(get)) return;
    if (!isTauriRuntime()) {
      set({
        serviceInstalled: false,
        serviceRunning: false,
        serviceCoreOutdated: false,
        tunEnabled: false,
        leakProtectionEnabled: false,
      });
      return;
    }
    if (get().serviceBusy) return;
    set({ serviceBusy: true });
    try {
      const status = await ipcUninstallService();
      if (status) get().applyRuntimeStatus(status);
      void get().syncMihomoData();
      get().pushToast({ title: i18n.t("store.core.serviceUninstalled") });
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.core.serviceUninstallFailed"), err);
    } finally {
      set({ serviceBusy: false });
    }
  },
  startCore: async () => {
    if (!desktopActionAvailable(get)) return;
    try {
      const status = await ipcStartCore();
      if (status) get().applyRuntimeStatus(status);
      void get().syncMihomoData();
      get().pushToast({ title: i18n.t("store.core.coreStarted"), variant: "success" });
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.core.coreStartFailed"), err);
    }
  },
  stopCore: async () => {
    if (!desktopActionAvailable(get)) return;
    try {
      const status = await ipcStopCore();
      if (status) get().applyRuntimeStatus(status);
      set({ currentUpload: 0, currentDownload: 0 });
      get().pushToast({ title: i18n.t("store.core.coreStopped") });
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.core.coreStopFailed"), err);
    }
  },
  restartCore: async () => {
    if (!desktopActionAvailable(get)) return;
    try {
      const status = await ipcRestartCore();
      if (status) get().applyRuntimeStatus(status);
      void get().syncMihomoData();
      get().pushToast({ title: i18n.t("store.core.coreRestarted"), variant: "success" });
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.core.coreRestartFailed"), err);
    }
  },
  updateSettings: async (patch) => {
    if (!desktopActionAvailable(get)) return;
    const keys = Object.keys(patch) as Array<keyof SettingsPatch>;
    if (keys.length === 0) return;

    const seq = ++settingsRequestSeq;
    const prevSnapshot: Partial<AppState> = {};
    const current = get();
    for (const key of keys) {
      (prevSnapshot as Record<string, unknown>)[key] = current[key];
      latestSettingsRequestByField.set(key, seq);
    }
    set(patch);

    const isLatestForAllFields = () =>
      keys.every((key) => latestSettingsRequestByField.get(key) === seq);

    try {
      const status = await ipcSaveSettings(patch);
      // A newer request for any patched field owns the optimistic state now;
      // skip both the stale runtime snapshot and its success toast.
      if (!isLatestForAllFields()) return;
      if (status) get().applyRuntimeStatus(status);
      get().pushToast({ title: i18n.t("store.core.settingsSaved"), variant: "success" });
    } catch (err) {
      const rollback: Partial<AppState> = {};
      let rolledBack = false;
      for (const key of keys) {
        if (latestSettingsRequestByField.get(key) !== seq) continue;
        (rollback as Record<string, unknown>)[key] = (prevSnapshot as Record<string, unknown>)[key];
        rolledBack = true;
      }
      if (!rolledBack) return;
      set(rollback);
      showErrorToast(get().pushToast, i18n.t("store.core.settingsSaveFailed"), err);
    }
  },
  applyGeodataStatus: (status) => set({ geodataStatus: status }),
  refreshGeodata: async () => {
    if (!desktopActionAvailable(get)) return;
    if (get().geodataUpdating || get().geodataImporting) return;
    set({ geodataUpdating: true });
    try {
      const status = await ipcUpdateGeodata();
      if (status) set({ geodataStatus: status });
      get().pushToast({ title: i18n.t("store.core.geodataUpdated"), variant: "success" });
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.core.geodataUpdateFailed"), err);
    } finally {
      set({ geodataUpdating: false });
    }
  },
  importLocalGeodataFile: async (sourcePath) => {
    if (!isTauriRuntime()) return false;
    if (get().geodataImporting || get().geodataUpdating) return false;
    set({ geodataImporting: true });
    try {
      const result = await ipcImportLocalGeodata(sourcePath);
      if (!result) return false;
      set({ geodataStatus: result.status });
      get().pushToast({
        title: i18n.t("settings.geodata.actions.importSuccess", { name: result.fileName }),
        variant: "success",
      });
      return true;
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("settings.geodata.actions.importFailed"), err);
      return false;
    } finally {
      set({ geodataImporting: false });
    }
  },
  applyCoreUpdateStatus: (status) => set({ coreUpdateStatus: status }),
  updateCore: async () => {
    if (!desktopActionAvailable(get)) return;
    if (get().coreUpdating) return;
    const before = get().coreUpdateStatus;
    set({ coreUpdating: true });
    try {
      const next = await ipcUpdateCore();
      if (next) {
        set({ coreUpdateStatus: next });
        const upToDate =
          !!next.currentVersion &&
          !!next.latestVersion &&
          next.currentVersion === next.latestVersion;
        const updated = !!before?.updateAvailable && upToDate;
        if (updated) {
          get().pushToast({
            title: i18n.t("store.core.coreUpdatedTo", { version: next.latestVersion }),
            variant: "success",
          });
        } else if (upToDate) {
          get().pushToast({
            title: i18n.t("store.core.coreUpToDate"),
            description: next.currentVersion ?? undefined,
          });
        } else if (next.updateAvailable) {
          get().pushToast({
            title: i18n.t("store.core.coreUpdated"),
            description: i18n.t("store.core.coreVersionDescription", {
              current: next.currentVersion ?? i18n.t("store.core.unknownVersion"),
              latest: next.latestVersion,
            }),
            variant: "success",
          });
        } else {
          get().pushToast({ title: i18n.t("store.core.coreUpToDate") });
        }
      }
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.core.coreUpdateFailed"), err);
    } finally {
      set({ coreUpdating: false });
    }
  },
  applyAppUpdateStatus: (status) => set({ appUpdateStatus: status }),
  applyAppUpdateProgress: (progress) => set({ appUpdateProgress: progress }),
  checkAppUpdate: async () => {
    if (!desktopActionAvailable(get)) return;
    if (get().appUpdateChecking || get().appUpdateInstalling) return;
    set({ appUpdateChecking: true });
    try {
      const next = await ipcCheckAppUpdate();
      if (next) {
        set({ appUpdateStatus: next });
        if (next.restartRequired) {
          get().pushToast({
            title: i18n.t("store.core.appUpdateInstalled"),
            description: i18n.t("store.core.appUpdateRestartHint"),
          });
        } else if (next.updateAvailable) {
          get().pushToast({
            title: i18n.t("store.core.appUpdateAvailable", {
              version: next.latestVersion ?? "",
            }),
            variant: "success",
          });
        } else {
          get().pushToast({
            title: i18n.t("store.core.appUpToDate"),
            description: next.currentVersion ? `v${next.currentVersion}` : undefined,
          });
        }
      }
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.core.appUpdateCheckFailed"), err);
    } finally {
      set({ appUpdateChecking: false });
    }
  },
  installAppUpdate: async () => {
    if (!desktopActionAvailable(get)) return;
    if (get().appUpdateInstalling || get().appUpdateChecking) return;
    set({ appUpdateInstalling: true, appUpdateProgress: null });
    try {
      const next = await ipcInstallAppUpdate();
      if (next) {
        set({ appUpdateStatus: next });
        if (next.restartRequired) {
          get().pushToast({
            title: i18n.t("store.core.appUpdateInstalled"),
            description: i18n.t("store.core.appUpdateRestartHint"),
            variant: "success",
          });
        } else if (!next.updateAvailable) {
          get().pushToast({
            title: i18n.t("store.core.appUpToDate"),
            description: next.currentVersion ? `v${next.currentVersion}` : undefined,
          });
        }
      }
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.core.appUpdateInstallFailed"), err);
    } finally {
      set({ appUpdateInstalling: false, appUpdateProgress: null });
    }
  },
  restartApp: async () => {
    if (!desktopActionAvailable(get)) return;
    try {
      await ipcRestartApp();
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.core.appRestartFailed"), err);
    }
  },
});
