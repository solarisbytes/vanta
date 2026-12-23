import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AppSettings, ProfileMeta } from "@/types/vanta";

const mocks = vi.hoisted(() => ({
  isTauriRuntime: vi.fn(() => true),
  listProfiles: vi.fn(),
  getSettings: vi.fn(),
  getCompositionDiagnostics: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    isTauriRuntime: mocks.isTauriRuntime,
    listProfiles: mocks.listProfiles,
    getSettings: mocks.getSettings,
    getCompositionDiagnostics: mocks.getCompositionDiagnostics,
  };
});

vi.resetModules();

const { useAppStore } = await import("../useAppStore");

const SAMPLE_PROFILE: ProfileMeta = {
  id: "profile-auto-1",
  name: "Imported Subscription",
  type: "remote",
  url: "https://example.com/sub.yaml",
  updatedAt: 1767225600000,
  usedBytes: 0,
  totalBytes: 0,
  nodeCount: 12,
  ruleCount: 150,
  yamlPreview: "",
};

const SECOND_PROFILE: ProfileMeta = {
  ...SAMPLE_PROFILE,
  id: "profile-2",
  name: "Secondary Subscription",
};

const BASE_SETTINGS = {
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
  activeProfileId: "",
  composition: { sources: [] },
} as unknown as AppSettings;

beforeEach(() => {
  mocks.isTauriRuntime.mockReturnValue(true);
  mocks.listProfiles.mockReset();
  mocks.getSettings.mockReset();
  mocks.getCompositionDiagnostics.mockReset();
  mocks.getCompositionDiagnostics.mockResolvedValue(null);

  useAppStore.setState({
    profiles: [],
    activeProfileId: "",
    composition: { sources: [] },
    compositionDiagnostics: null,
  });
});

describe("profileSlice reloadProfiles", () => {
  it("syncs profiles, composition, and activeProfileId from getSettings after auto-activation", async () => {
    mocks.listProfiles.mockResolvedValue([SAMPLE_PROFILE]);
    mocks.getSettings.mockResolvedValue({
      ...BASE_SETTINGS,
      activeProfileId: SAMPLE_PROFILE.id,
      composition: { sources: [{ profileId: SAMPLE_PROFILE.id, mode: "full" }] },
    });

    await useAppStore.getState().reloadProfiles();

    const state = useAppStore.getState();
    expect(state.profiles).toEqual([SAMPLE_PROFILE]);
    expect(state.composition).toEqual({
      sources: [{ profileId: SAMPLE_PROFILE.id, mode: "full" }],
    });
    expect(state.activeProfileId).toBe(SAMPLE_PROFILE.id);
    expect(mocks.getCompositionDiagnostics).toHaveBeenCalledTimes(1);
  });

  it("falls back to legacy activeProfileId when settings composition sources are empty", async () => {
    mocks.listProfiles.mockResolvedValue([SECOND_PROFILE]);
    mocks.getSettings.mockResolvedValue({
      ...BASE_SETTINGS,
      activeProfileId: SECOND_PROFILE.id,
      composition: { sources: [] },
    });

    await useAppStore.getState().reloadProfiles();

    const state = useAppStore.getState();
    expect(state.composition).toEqual({
      sources: [{ profileId: SECOND_PROFILE.id, mode: "full" }],
    });
    expect(state.activeProfileId).toBe(SECOND_PROFILE.id);
  });

  it("clears composition and activeProfileId when settings report no active sources", async () => {
    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      composition: { sources: [{ profileId: SAMPLE_PROFILE.id, mode: "full" }] },
    });
    mocks.listProfiles.mockResolvedValue([]);
    mocks.getSettings.mockResolvedValue({
      ...BASE_SETTINGS,
      activeProfileId: "",
      composition: { sources: [] },
    });

    await useAppStore.getState().reloadProfiles();

    const state = useAppStore.getState();
    expect(state.profiles).toEqual([]);
    expect(state.composition).toEqual({ sources: [] });
    expect(state.activeProfileId).toBe("");
  });

  it("preserves existing composition and activeProfileId when getSettings rejects", async () => {
    const existingComposition = {
      sources: [{ profileId: SAMPLE_PROFILE.id, mode: "full" as const }],
    };
    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      composition: existingComposition,
    });
    mocks.listProfiles.mockResolvedValue([SAMPLE_PROFILE, SECOND_PROFILE]);
    mocks.getSettings.mockRejectedValue(new Error("settings read failed"));

    await useAppStore.getState().reloadProfiles();

    const state = useAppStore.getState();
    expect(state.profiles).toEqual([SAMPLE_PROFILE, SECOND_PROFILE]);
    expect(state.composition).toEqual(existingComposition);
    expect(state.activeProfileId).toBe(SAMPLE_PROFILE.id);
    expect(mocks.getCompositionDiagnostics).toHaveBeenCalledTimes(1);
  });

  it("skips IPC when outside the Tauri runtime", async () => {
    mocks.isTauriRuntime.mockReturnValue(false);

    await useAppStore.getState().reloadProfiles();

    expect(mocks.listProfiles).not.toHaveBeenCalled();
    expect(mocks.getSettings).not.toHaveBeenCalled();
    expect(mocks.getCompositionDiagnostics).not.toHaveBeenCalled();
  });
});
