import { act, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { ProfileMeta, RuntimeStatus } from "@/types/vanta";

const noopUnlisten = () => Promise.resolve(() => {});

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
  getCompositionDiagnostics: vi.fn(),
  takePendingDeepLink: vi.fn(),
  syncTraySummary: vi.fn(),
  reconcileRuntime: vi.fn(),
  runEgressDiagnostics: vi.fn(),
  getMihomoProxies: vi.fn(),
  getMihomoRules: vi.fn(),
  getMihomoConnections: vi.fn(),
  getMihomoProxyProviders: vi.fn(),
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
    getCompositionDiagnostics: mocks.getCompositionDiagnostics,
    takePendingDeepLink: mocks.takePendingDeepLink,
    syncTraySummary: mocks.syncTraySummary,
    reconcileRuntime: mocks.reconcileRuntime,
    runEgressDiagnostics: mocks.runEgressDiagnostics,
    getMihomoProxies: mocks.getMihomoProxies,
    getMihomoRules: mocks.getMihomoRules,
    getMihomoConnections: mocks.getMihomoConnections,
    getMihomoProxyProviders: mocks.getMihomoProxyProviders,
    listenTrayActions: vi.fn(noopUnlisten),
    listenDeepLinkImport: vi.fn(noopUnlisten),
    listenFileDrop: vi.fn(noopUnlisten),
    listenTrayError: vi.fn(noopUnlisten),
    listenRuntimeStatus: vi.fn(noopUnlisten),
    listenConnectionsSnapshot: vi.fn(noopUnlisten),
    listenCoreLogs: vi.fn(noopUnlisten),
    listenMihomoTraffic: vi.fn(noopUnlisten),
    listenMihomoMemory: vi.fn(noopUnlisten),
    listenProfilesUpdated: vi.fn(noopUnlisten),
    listenGeodataUpdated: vi.fn(noopUnlisten),
    listenCoreUpdateStatus: vi.fn(noopUnlisten),
    listenAppUpdateStatus: vi.fn(noopUnlisten),
    listenAppUpdateProgress: vi.fn(noopUnlisten),
    listenOverridesUpdated: vi.fn(noopUnlisten),
    listenProfileRefreshBlocked: vi.fn(noopUnlisten),
    listenProfileAlert: vi.fn(noopUnlisten),
    listenBackgroundError: vi.fn(noopUnlisten),
    listenHealthFailover: vi.fn(noopUnlisten),
    listenBackupFailed: vi.fn(noopUnlisten),
    listenProfileDiff: vi.fn(noopUnlisten),
  };
});

vi.mock("@/components/layout/AppShell", () => ({
  AppShell: ({ children }: { children: ReactNode }) => (
    <div data-testid="app-shell">{children}</div>
  ),
}));

vi.mock("@/pages/Dashboard", () => ({
  DashboardPage: () => <div data-testid="dashboard-page" />,
}));

vi.mock("@/lib/windowActivity", () => ({
  isMainWindowActive: vi.fn().mockResolvedValue(false),
}));

vi.resetModules();

const [{ default: App }, { useAppStore }, { default: i18n }] = await Promise.all([
  import("./App"),
  import("@/stores/useAppStore"),
  import("@/i18n"),
]);

const RUNNING_STATUS: RuntimeStatus = {
  coreRunning: true,
  coreVersion: "1.19.0",
  binaryFound: true,
  observedMode: "rule",
  desiredMode: "rule",
  systemProxy: false,
  tunEnabled: false,
  tunSupported: true,
  leakProtectionEnabled: false,
  serviceInstalled: false,
  serviceRunning: false,
  serviceVersion: null,
  serviceCompatible: true,
  serviceCoreOutdated: false,
  controllerAddr: "127.0.0.1:9097",
  mixedPort: 7897,
  lastError: null,
  storageWarning: null,
};

const EXISTING_PROFILE: ProfileMeta = {
  id: "profile-existing",
  name: "Existing Subscription",
  type: "remote",
  url: "https://example.com/sub.yaml",
  updatedAt: 1767225600000,
  usedBytes: 0,
  totalBytes: 0,
  nodeCount: 16,
  ruleCount: 240,
  yamlPreview: "",
};

beforeAll(() => {
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    value: vi.fn().mockImplementation((query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    })),
  });
});

beforeEach(async () => {
  await i18n.changeLanguage("zh-CN");
  mocks.isTauriRuntime.mockReturnValue(true);
  mocks.getRuntimeStatus.mockResolvedValue(RUNNING_STATUS);
  mocks.getSettings.mockResolvedValue(null);
  mocks.getUiState.mockResolvedValue({
    theme: "system",
    language: "zh-CN",
    sidebarCollapsed: false,
    activePage: "dashboard",
    onboardingCompleted: false,
  });
  mocks.patchUiState.mockResolvedValue(null);
  mocks.listProfiles.mockResolvedValue([]);
  mocks.getOverrides.mockResolvedValue(null);
  mocks.getGeodataStatus.mockResolvedValue(null);
  mocks.getCoreUpdateStatus.mockResolvedValue(null);
  mocks.getAppUpdateStatus.mockResolvedValue(null);
  mocks.getRecentLogs.mockResolvedValue([]);
  mocks.getCompositionDiagnostics.mockResolvedValue(null);
  mocks.takePendingDeepLink.mockResolvedValue(null);
  mocks.syncTraySummary.mockResolvedValue(undefined);
  mocks.reconcileRuntime.mockResolvedValue(null);
  mocks.runEgressDiagnostics.mockResolvedValue(null);
  mocks.getMihomoProxies.mockResolvedValue(null);
  mocks.getMihomoRules.mockResolvedValue([]);
  mocks.getMihomoConnections.mockResolvedValue(null);
  mocks.getMihomoProxyProviders.mockResolvedValue([]);

  useAppStore.setState({
    activePage: "dashboard",
    language: "zh-CN",
    hydrated: false,
    profilesHydrated: false,
    profiles: [],
    activeProfileId: "",
    composition: { sources: [] },
    coreRunning: false,
    onboardingCompleted: false,
    onboardingOpen: false,
    commandOpen: false,
    targetDiagnostics: { open: false, target: "", probeNode: null },
    addProfileModal: { open: false, initialDeepLink: null, initialImportPreview: null },
    autoTestOnStartup: false,
    autoTestIntervalMin: 0,
    toasts: [],
  });
});

describe("App onboarding auto-open and modal suspension", () => {
  it("auto-opens OnboardingWizardModal once for a brand-new desktop user even when coreRunning is true", async () => {
    render(<App />);

    await waitFor(() => {
      expect(useAppStore.getState().hydrated).toBe(true);
      expect(useAppStore.getState().profilesHydrated).toBe(true);
      expect(useAppStore.getState().coreRunning).toBe(true);
      expect(useAppStore.getState().onboardingOpen).toBe(true);
    });

    expect(await screen.findByRole("dialog", { name: "快速上手" })).toBeTruthy();

    act(() => {
      useAppStore.getState().setOnboardingOpen(false);
    });
    expect(useAppStore.getState().onboardingOpen).toBe(false);
  });

  it("does not auto-open OnboardingWizardModal for an existing user with profiles", async () => {
    mocks.listProfiles.mockResolvedValue([EXISTING_PROFILE]);

    render(<App />);

    await waitFor(() => {
      expect(useAppStore.getState().hydrated).toBe(true);
      expect(useAppStore.getState().profilesHydrated).toBe(true);
    });

    expect(useAppStore.getState().profiles).toHaveLength(1);
    expect(useAppStore.getState().onboardingOpen).toBe(false);
    expect(screen.queryByRole("dialog", { name: "快速上手" })).toBeNull();
  });

  it("does not auto-open OnboardingWizardModal when listProfiles fails during hydration", async () => {
    mocks.listProfiles.mockRejectedValue(new Error("failed to read profiles"));

    render(<App />);

    await waitFor(() => {
      expect(useAppStore.getState().hydrated).toBe(true);
    });

    expect(useAppStore.getState().profilesHydrated).toBe(false);
    expect(useAppStore.getState().profiles).toEqual([]);
    expect(useAppStore.getState().onboardingOpen).toBe(false);
    expect(screen.queryByRole("dialog", { name: "快速上手" })).toBeNull();
  });

  it("does not auto-open OnboardingWizardModal in plain browser mode", async () => {
    mocks.isTauriRuntime.mockReturnValue(false);

    render(<App />);

    await waitFor(() => {
      expect(useAppStore.getState().hydrated).toBe(true);
      expect(useAppStore.getState().profilesHydrated).toBe(true);
    });

    expect(useAppStore.getState().onboardingOpen).toBe(false);
    expect(screen.queryByRole("dialog", { name: "快速上手" })).toBeNull();
  });

  it("suspends OnboardingWizardModal while TargetDiagnosticsDrawer or CommandPalette is open and resumes on close", async () => {
    render(<App />);

    await waitFor(() => {
      expect(screen.getByRole("dialog", { name: "快速上手" })).toBeTruthy();
    });

    act(() => {
      useAppStore.getState().openTargetDiagnostics("example.com");
    });

    await waitFor(() => {
      const dialogs = screen.getAllByRole("dialog");
      expect(dialogs).toHaveLength(1);
      expect(screen.queryByRole("dialog", { name: "快速上手" })).toBeNull();
    });

    act(() => {
      useAppStore.getState().closeTargetDiagnostics();
    });

    await waitFor(() => {
      const dialogs = screen.getAllByRole("dialog");
      expect(dialogs).toHaveLength(1);
      expect(screen.getByRole("dialog", { name: "快速上手" })).toBeTruthy();
    });

    act(() => {
      useAppStore.getState().setCommandOpen(true);
    });

    await waitFor(() => {
      const dialogs = screen.getAllByRole("dialog");
      expect(dialogs).toHaveLength(1);
      expect(screen.getByRole("dialog", { name: "快速命令" })).toBeTruthy();
      expect(screen.queryByRole("dialog", { name: "快速上手" })).toBeNull();
    });

    act(() => {
      useAppStore.getState().setCommandOpen(false);
    });

    await waitFor(() => {
      const dialogs = screen.getAllByRole("dialog");
      expect(dialogs).toHaveLength(1);
      expect(screen.getByRole("dialog", { name: "快速上手" })).toBeTruthy();
    });
  });
});
