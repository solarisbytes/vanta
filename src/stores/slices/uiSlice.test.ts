import { beforeEach, describe, expect, it, vi } from "vitest";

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
  autoUpdateSubscriptions: true,
  subscriptionUpdateIntervalHours: 12,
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
});
