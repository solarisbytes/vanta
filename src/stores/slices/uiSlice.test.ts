import { beforeEach, describe, expect, it, vi } from "vitest";
import type { OverrideFileV2 } from "@/types/vanta";

const mocks = vi.hoisted(() => ({
  getRuntimeStatus: vi.fn(),
  getSettings: vi.fn(),
  getUiState: vi.fn(),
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
    isTauriRuntime: () => true,
    getRuntimeStatus: mocks.getRuntimeStatus,
    getSettings: mocks.getSettings,
    getUiState: mocks.getUiState,
    listProfiles: mocks.listProfiles,
    getOverrides: mocks.getOverrides,
    getGeodataStatus: mocks.getGeodataStatus,
    getCoreUpdateStatus: mocks.getCoreUpdateStatus,
    getAppUpdateStatus: mocks.getAppUpdateStatus,
    getRecentLogs: mocks.getRecentLogs,
    applyOverrides: mocks.applyOverrides,
  };
});

import { useAppStore } from "../useAppStore";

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
  mocks.getRuntimeStatus.mockResolvedValue(null);
  mocks.getSettings.mockResolvedValue(null);
  mocks.getUiState.mockResolvedValue(null);
  mocks.listProfiles.mockResolvedValue(null);
  mocks.getOverrides.mockResolvedValue(null);
  mocks.getGeodataStatus.mockResolvedValue(null);
  mocks.getCoreUpdateStatus.mockResolvedValue(null);
  mocks.getAppUpdateStatus.mockResolvedValue(null);
  mocks.getRecentLogs.mockResolvedValue(null);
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
