import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { OverrideFileV2 } from "@/types/vanta";

const mocks = vi.hoisted(() => ({
  isTauriRuntime: vi.fn(() => true),
  getRuntimeStatus: vi.fn(),
  getSettings: vi.fn(),
  getUiState: vi.fn(),
  patchUiState: vi.fn(),
  listProfiles: vi.fn(),
  getOverrides: vi.fn(),
  getGeodataStatus: vi.fn(),
  getCoreUpdateStatus: vi.fn(),
  getAppUpdateStatus: vi.fn(),
  getRecentLogs: vi.fn(),
  applyOverrides: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    isTauriRuntime: mocks.isTauriRuntime,
    getRuntimeStatus: mocks.getRuntimeStatus,
    getSettings: mocks.getSettings,
    getUiState: mocks.getUiState,
    patchUiState: mocks.patchUiState,
    listProfiles: mocks.listProfiles,
    getOverrides: mocks.getOverrides,
    getGeodataStatus: mocks.getGeodataStatus,
    getCoreUpdateStatus: mocks.getCoreUpdateStatus,
    getAppUpdateStatus: mocks.getAppUpdateStatus,
    getRecentLogs: mocks.getRecentLogs,
    applyOverrides: mocks.applyOverrides,
  };
});

vi.resetModules();

const [{ useAppStore }, { UI_STATE_STORAGE_KEY }, { default: i18n }] = await Promise.all([
  import("../useAppStore"),
  import("../uiPersistence"),
  import("@/i18n"),
]);

beforeAll(async () => {
  await i18n.changeLanguage("zh-CN");
});

const baseSettings = {
  mixedPort: 7897,
  allowLan: false,
  ipv6: false,
  mode: "rule",
  systemProxy: false,
  tunEnabled: false,
  leakProtectionEnabled: false,
  leakProtectionStrict: false,
  controllerPort: 9097,
  bypassList: "",
  autostart: false,
  silentStart: false,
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
  appAutoCheck: true,
  appAutoCheckIntervalHours: 24,
  logRetentionDays: 7,
  coreLogLevel: "warning",
  autoSelectFastest: false,
  tunDnsPolicy: "leak_safe",
  tunDnsNameservers: "",
} as const;

beforeEach(() => {
  mocks.isTauriRuntime.mockReturnValue(true);
  mocks.getRuntimeStatus.mockResolvedValue(null);
  mocks.getSettings.mockResolvedValue(null);
  mocks.getUiState.mockResolvedValue(null);
  mocks.patchUiState.mockReset();
  mocks.patchUiState.mockResolvedValue(null);
  mocks.listProfiles.mockResolvedValue(null);
  mocks.getOverrides.mockResolvedValue(null);
  mocks.getGeodataStatus.mockResolvedValue(null);
  mocks.getCoreUpdateStatus.mockResolvedValue(null);
  mocks.getAppUpdateStatus.mockResolvedValue(null);
  mocks.getRecentLogs.mockResolvedValue(null);
  window.localStorage.removeItem(UI_STATE_STORAGE_KEY);
});

afterEach(() => {
  vi.useRealTimers();
});

describe("hydrateFromBackend traySpeed", () => {
  it("defaults to false when the persisted settings omit traySpeed", async () => {
    useAppStore.setState({ traySpeed: true });
    mocks.getSettings.mockResolvedValue(baseSettings);

    await useAppStore.getState().hydrateFromBackend();

    expect(useAppStore.getState().traySpeed).toBe(false);
  });

  it("keeps an explicit persisted traySpeed", async () => {
    useAppStore.setState({ traySpeed: false });
    mocks.getSettings.mockResolvedValue({ ...baseSettings, traySpeed: true });

    await useAppStore.getState().hydrateFromBackend();

    expect(useAppStore.getState().traySpeed).toBe(true);
  });

  it("defaults info-node filter settings when omitted from persisted settings", async () => {
    useAppStore.setState({ filterInfoNodes: false, infoNodeBlocklist: ["stale"] });
    mocks.getSettings.mockResolvedValue(baseSettings);

    await useAppStore.getState().hydrateFromBackend();

    expect(useAppStore.getState().filterInfoNodes).toBe(true);
    expect(useAppStore.getState().infoNodeBlocklist).toEqual([]);
  });

  it("keeps explicit info-node filter settings", async () => {
    mocks.getSettings.mockResolvedValue({
      ...baseSettings,
      filterInfoNodes: false,
      infoNodeBlocklist: ["倍率"],
    });

    await useAppStore.getState().hydrateFromBackend();

    expect(useAppStore.getState().filterInfoNodes).toBe(false);
    expect(useAppStore.getState().infoNodeBlocklist).toEqual(["倍率"]);
  });
});

const sampleOverrides: OverrideFileV2 = {
  version: 2,
  policies: [
    {
      id: "p1",
      name: "HK",
      enabled: true,
      egress: { kind: "filter", include: ["HK"], exclude: [] },
      scheduler: { kind: "select" },
      mergedGroups: [],
      matchedRules: [],
      placements: [],
    },
  ],
  rules: [],
};

describe("hydrateFromBackend overrides readiness", () => {
  it("does not treat a rejected get_overrides as an empty overrides file", async () => {
    mocks.applyOverrides.mockReset();
    mocks.getOverrides.mockRejectedValueOnce(new Error("overrides boom"));
    useAppStore.setState({
      hydrated: false,
      overridesHydrated: false,
      overridesLoadError: null,
      policySaved: { version: 2, policies: [], rules: [] },
      policyDraft: { version: 2, policies: [], rules: [] },
      toasts: [],
    });

    await useAppStore.getState().hydrateFromBackend();

    const state = useAppStore.getState();
    expect(state.hydrated).toBe(true);
    expect(state.overridesHydrated).toBe(false);
    expect(state.overridesLoadError).toContain("overrides boom");
    expect(state.policySaved.policies).toHaveLength(0);

    // Draft edits are ignored and apply calls never reach the backend.
    state.dispatchPolicyDraft({ type: "deletePolicy", id: "anything" });
    expect(useAppStore.getState().policyDraft.policies).toHaveLength(0);
    await expect(useAppStore.getState().applyPolicyDraft()).resolves.toBeNull();
    await expect(useAppStore.getState().commitPolicyOverrides(sampleOverrides)).resolves.toBeNull();
    expect(mocks.applyOverrides).not.toHaveBeenCalled();
  });

  it("retryHydrateOverrides loads overrides after a failure and clears the error", async () => {
    mocks.getOverrides
      .mockRejectedValueOnce(new Error("overrides boom"))
      .mockResolvedValueOnce(sampleOverrides);
    useAppStore.setState({
      hydrated: false,
      overridesHydrated: false,
      overridesLoadError: null,
      policySaved: { version: 2, policies: [], rules: [] },
      policyDraft: { version: 2, policies: [], rules: [] },
      toasts: [],
    });

    await useAppStore.getState().hydrateFromBackend();
    expect(useAppStore.getState().overridesHydrated).toBe(false);

    await useAppStore.getState().retryHydrateOverrides();

    const state = useAppStore.getState();
    expect(state.overridesHydrated).toBe(true);
    expect(state.overridesLoadError).toBeNull();
    expect(state.policySaved.policies.map((policy) => policy.id)).toEqual(["p1"]);
    expect(state.policyDraft.policies.map((policy) => policy.id)).toEqual(["p1"]);
  });

  it("keeps overrides unhydrated when a retry also fails", async () => {
    mocks.getOverrides
      .mockRejectedValueOnce(new Error("first"))
      .mockRejectedValueOnce(new Error("second"));
    useAppStore.setState({
      hydrated: false,
      overridesHydrated: false,
      overridesLoadError: null,
      toasts: [],
    });

    await useAppStore.getState().hydrateFromBackend();
    await useAppStore.getState().retryHydrateOverrides();

    const state = useAppStore.getState();
    expect(state.overridesHydrated).toBe(false);
    expect(state.overridesLoadError).toContain("second");
  });
});

describe("onboarding UI state", () => {
  it("hydrates onboardingCompleted from getUiState", async () => {
    useAppStore.setState({ onboardingCompleted: false });
    mocks.getUiState.mockResolvedValue({
      theme: "dark",
      language: "en-US",
      sidebarCollapsed: true,
      activePage: "proxies",
      onboardingCompleted: true,
    });

    await useAppStore.getState().hydrateFromBackend();

    expect(useAppStore.getState().onboardingCompleted).toBe(true);
  });

  it("keeps current default when legacy getUiState omits onboardingCompleted", async () => {
    useAppStore.setState({ onboardingCompleted: false });
    mocks.getUiState.mockResolvedValue({
      theme: "light",
      language: "zh-CN",
      sidebarCollapsed: false,
      activePage: "dashboard",
    });

    await useAppStore.getState().hydrateFromBackend();

    expect(useAppStore.getState().onboardingCompleted).toBe(false);
  });

  it("immediately flushes onboardingCompleted via patchUiState and persists localStorage", async () => {
    vi.useFakeTimers();
    useAppStore.setState({ onboardingCompleted: false });

    useAppStore.getState().setOnboardingCompleted(true);

    expect(useAppStore.getState().onboardingCompleted).toBe(true);
    const savedRaw = window.localStorage.getItem(UI_STATE_STORAGE_KEY);
    expect(savedRaw).not.toBeNull();
    expect(JSON.parse(savedRaw as string).onboardingCompleted).toBe(true);
    expect(mocks.patchUiState).toHaveBeenCalledTimes(1);
    expect(mocks.patchUiState).toHaveBeenCalledWith({ onboardingCompleted: true });

    mocks.patchUiState.mockRejectedValueOnce(new Error("disk full"));
    useAppStore.getState().setOnboardingCompleted(false);
    expect(useAppStore.getState().onboardingCompleted).toBe(false);
    expect(
      JSON.parse(window.localStorage.getItem(UI_STATE_STORAGE_KEY) as string).onboardingCompleted
    ).toBe(false);
    expect(mocks.patchUiState).toHaveBeenCalledTimes(2);
    expect(mocks.patchUiState).toHaveBeenLastCalledWith({ onboardingCompleted: false });
    await Promise.resolve();
  });

  it("tracks profilesHydrated accurately across empty, loaded, null, rejected, and browser hydrations", async () => {
    useAppStore.setState({ hydrated: false, profilesHydrated: false, profiles: [] });
    mocks.listProfiles.mockResolvedValueOnce([]);
    await useAppStore.getState().hydrateFromBackend();
    expect(useAppStore.getState().hydrated).toBe(true);
    expect(useAppStore.getState().profilesHydrated).toBe(true);
    expect(useAppStore.getState().profiles).toEqual([]);

    useAppStore.setState({ hydrated: false, profilesHydrated: false, profiles: [] });
    mocks.listProfiles.mockRejectedValueOnce(new Error("profiles disk error"));
    await useAppStore.getState().hydrateFromBackend();
    expect(useAppStore.getState().hydrated).toBe(true);
    expect(useAppStore.getState().profilesHydrated).toBe(false);

    useAppStore.setState({ hydrated: false, profilesHydrated: true, profiles: [] });
    mocks.listProfiles.mockResolvedValueOnce(null);
    await useAppStore.getState().hydrateFromBackend();
    expect(useAppStore.getState().hydrated).toBe(true);
    expect(useAppStore.getState().profilesHydrated).toBe(false);

    mocks.isTauriRuntime.mockReturnValue(false);
    useAppStore.setState({ hydrated: false, profilesHydrated: false });
    await useAppStore.getState().hydrateFromBackend();
    expect(useAppStore.getState().hydrated).toBe(true);
    expect(useAppStore.getState().profilesHydrated).toBe(true);
  });

  it("toggles onboardingOpen without calling patchUiState", async () => {
    vi.useFakeTimers();
    useAppStore.setState({ onboardingOpen: false });

    useAppStore.getState().setOnboardingOpen(true);
    expect(useAppStore.getState().onboardingOpen).toBe(true);

    useAppStore.getState().setOnboardingOpen(false);
    expect(useAppStore.getState().onboardingOpen).toBe(false);

    await vi.advanceTimersByTimeAsync(200);
    expect(mocks.patchUiState).not.toHaveBeenCalled();
    expect(window.localStorage.getItem(UI_STATE_STORAGE_KEY)).toBeNull();
  });
});
