import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  saveSettings: vi.fn(),
  syncProxyMode: vi.fn(),
  syncSystemProxy: vi.fn(),
  syncTunEnabled: vi.fn(),
  syncLeakProtection: vi.fn(),
  syncLeakProtectionStrict: vi.fn(),
  startCore: vi.fn(),
  stopCore: vi.fn(),
  restartCore: vi.fn(),
  updateGeodata: vi.fn(),
  updateCore: vi.fn(),
  checkAppUpdate: vi.fn(),
  installAppUpdate: vi.fn(),
  restartApp: vi.fn(),
  installService: vi.fn(),
  uninstallService: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    isTauriRuntime: () => false,
    saveSettings: mocks.saveSettings,
    syncProxyMode: mocks.syncProxyMode,
    syncSystemProxy: mocks.syncSystemProxy,
    syncTunEnabled: mocks.syncTunEnabled,
    syncLeakProtection: mocks.syncLeakProtection,
    syncLeakProtectionStrict: mocks.syncLeakProtectionStrict,
    startCore: mocks.startCore,
    stopCore: mocks.stopCore,
    restartCore: mocks.restartCore,
    updateGeodata: mocks.updateGeodata,
    updateCore: mocks.updateCore,
    checkAppUpdate: mocks.checkAppUpdate,
    installAppUpdate: mocks.installAppUpdate,
    restartApp: mocks.restartApp,
    installService: mocks.installService,
    uninstallService: mocks.uninstallService,
  };
});

import { useAppStore } from "../useAppStore";

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  for (const mock of Object.values(mocks)) mock.mockReset();
  useAppStore.setState({
    coreRunning: false,
    mode: "rule",
    desiredMode: "rule",
    systemProxy: false,
    desiredSystemProxy: false,
    tunEnabled: false,
    leakProtectionEnabled: false,
    leakProtectionStrict: false,
    mixedPort: 7897,
    allowLan: false,
    toasts: [],
  });
});

afterEach(() => {
  vi.unstubAllEnvs();
});

describe("non-Tauri production browser", () => {
  it("refuses core mutations without state changes or fake success toasts", async () => {
    vi.stubEnv("DEV", false);
    mocks.saveSettings.mockResolvedValue(null);
    mocks.syncProxyMode.mockResolvedValue(null);
    mocks.syncSystemProxy.mockResolvedValue(null);
    mocks.startCore.mockResolvedValue(null);
    mocks.stopCore.mockResolvedValue(null);

    await useAppStore.getState().updateSettings({ allowLan: true });
    await useAppStore.getState().setMode("global");
    await useAppStore.getState().toggleSystemProxy();
    await useAppStore.getState().startCore();
    await useAppStore.getState().stopCore();

    const state = useAppStore.getState();
    expect(state.allowLan).toBe(false);
    expect(state.mode).toBe("rule");
    expect(state.systemProxy).toBe(false);
    expect(state.coreRunning).toBe(false);
    for (const mock of [
      mocks.saveSettings,
      mocks.syncProxyMode,
      mocks.syncSystemProxy,
      mocks.startCore,
      mocks.stopCore,
    ]) {
      expect(mock).not.toHaveBeenCalled();
    }
    expect(state.toasts.length).toBeGreaterThan(0);
    expect(state.toasts.every((toast) => toast.variant === "error")).toBe(true);
  });
});

describe("DEV plain-browser demo", () => {
  it("keeps simulating success when a desktop wrapper returns null", async () => {
    vi.stubEnv("DEV", true);
    mocks.saveSettings.mockResolvedValue(null);

    await useAppStore.getState().updateSettings({ allowLan: true });

    const state = useAppStore.getState();
    expect(state.allowLan).toBe(true);
    expect(state.toasts.at(-1)?.variant).toBe("success");
  });
});

describe("updateSettings request ordering", () => {
  beforeEach(() => {
    vi.stubEnv("DEV", true);
  });

  it("a stale failure does not roll back a newer value for the same field", async () => {
    const first = deferred<null>();
    const second = deferred<null>();
    mocks.saveSettings.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    const firstCall = useAppStore.getState().updateSettings({ mixedPort: 1111 });
    const secondCall = useAppStore.getState().updateSettings({ mixedPort: 2222 });
    expect(useAppStore.getState().mixedPort).toBe(2222);

    second.resolve(null);
    await secondCall;
    expect(useAppStore.getState().mixedPort).toBe(2222);

    first.reject(new Error("stale failure"));
    await firstCall;

    const state = useAppStore.getState();
    expect(state.mixedPort).toBe(2222);
    expect(state.toasts.some((toast) => toast.variant === "error")).toBe(false);
    expect(state.toasts.filter((toast) => toast.variant === "success")).toHaveLength(1);
  });

  it("rolls back only the fields owned by the latest failed request", async () => {
    const first = deferred<null>();
    const second = deferred<null>();
    mocks.saveSettings.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    const firstCall = useAppStore.getState().updateSettings({ mixedPort: 1111, allowLan: true });
    const secondCall = useAppStore.getState().updateSettings({ mixedPort: 2222 });
    expect(useAppStore.getState().mixedPort).toBe(2222);
    expect(useAppStore.getState().allowLan).toBe(true);

    second.resolve(null);
    await secondCall;
    first.reject(new Error("partial failure"));
    await firstCall;

    const state = useAppStore.getState();
    // mixedPort is owned by the newer (successful) request, so it stays 2222.
    expect(state.mixedPort).toBe(2222);
    // allowLan was only touched by the failed request, so it rolls back.
    expect(state.allowLan).toBe(false);
  });

  it("does not emit a success toast from a superseded success", async () => {
    const first = deferred<null>();
    const second = deferred<null>();
    mocks.saveSettings.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    const firstCall = useAppStore.getState().updateSettings({ mixedPort: 1111 });
    const secondCall = useAppStore.getState().updateSettings({ mixedPort: 2222 });
    second.resolve(null);
    await secondCall;
    first.resolve(null);
    await firstCall;

    expect(
      useAppStore.getState().toasts.filter((toast) => toast.variant === "success")
    ).toHaveLength(1);
  });
});

describe("core toggle request ordering", () => {
  beforeEach(() => {
    vi.stubEnv("DEV", true);
  });

  it("does not let a stale mode failure overwrite a newer successful mode", async () => {
    const first = deferred<null>();
    const second = deferred<null>();
    mocks.syncProxyMode.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    const firstCall = useAppStore.getState().setMode("global");
    const secondCall = useAppStore.getState().setMode("direct");
    expect(useAppStore.getState().mode).toBe("direct");

    second.resolve(null);
    await secondCall;
    first.reject(new Error("stale failure"));
    await firstCall;

    const state = useAppStore.getState();
    expect(state.mode).toBe("direct");
    expect(state.toasts.some((toast) => toast.variant === "error")).toBe(false);
    expect(state.toasts.filter((toast) => toast.variant === "success")).toHaveLength(1);
  });

  it("does not let a stale system proxy failure overwrite a newer successful toggle", async () => {
    const first = deferred<null>();
    const second = deferred<null>();
    mocks.syncSystemProxy.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    const firstCall = useAppStore.getState().toggleSystemProxy();
    const secondCall = useAppStore.getState().toggleSystemProxy();
    expect(useAppStore.getState().systemProxy).toBe(false);

    second.resolve(null);
    await secondCall;
    first.reject(new Error("stale failure"));
    await firstCall;

    const state = useAppStore.getState();
    expect(state.systemProxy).toBe(false);
    expect(state.toasts.some((toast) => toast.variant === "error")).toBe(false);
  });

  it("does not let a stale tun failure overwrite a newer successful toggle", async () => {
    const first = deferred<null>();
    const second = deferred<null>();
    mocks.syncTunEnabled.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    const firstCall = useAppStore.getState().toggleTun();
    const secondCall = useAppStore.getState().toggleTun();
    expect(useAppStore.getState().tunEnabled).toBe(false);

    second.resolve(null);
    await secondCall;
    first.reject(new Error("stale failure"));
    await firstCall;

    expect(useAppStore.getState().tunEnabled).toBe(false);
    expect(useAppStore.getState().toasts.some((toast) => toast.variant === "error")).toBe(false);
  });

  it("rolls back tun and leak protection together when the latest tun toggle fails", async () => {
    useAppStore.setState({ tunEnabled: true, leakProtectionEnabled: true });
    mocks.syncTunEnabled.mockRejectedValueOnce(new Error("tun failed"));

    await useAppStore.getState().toggleTun(false);

    const state = useAppStore.getState();
    expect(state.tunEnabled).toBe(true);
    expect(state.leakProtectionEnabled).toBe(true);
    expect(state.toasts.some((toast) => toast.variant === "error")).toBe(true);
  });

  it("does not let a stale leak protection failure overwrite a newer success", async () => {
    useAppStore.setState({ leakProtectionEnabled: true, tunEnabled: true });
    const first = deferred<null>();
    const second = deferred<null>();
    mocks.syncLeakProtection.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    const firstCall = useAppStore.getState().toggleLeakProtection(false);
    const secondCall = useAppStore.getState().toggleLeakProtection(true);
    expect(useAppStore.getState().leakProtectionEnabled).toBe(true);

    second.resolve(null);
    await secondCall;
    first.reject(new Error("stale failure"));
    await firstCall;

    expect(useAppStore.getState().leakProtectionEnabled).toBe(true);
    expect(useAppStore.getState().toasts.some((toast) => toast.variant === "error")).toBe(false);
  });

  it("does not let a stale strict-mode failure overwrite a newer success", async () => {
    useAppStore.setState({ leakProtectionEnabled: true, leakProtectionStrict: false });
    const first = deferred<null>();
    const second = deferred<null>();
    mocks.syncLeakProtectionStrict
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);

    const firstCall = useAppStore.getState().toggleLeakProtectionStrict(true);
    const secondCall = useAppStore.getState().toggleLeakProtectionStrict(false);
    expect(useAppStore.getState().leakProtectionStrict).toBe(false);

    second.resolve(null);
    await secondCall;
    first.reject(new Error("stale failure"));
    await firstCall;

    expect(useAppStore.getState().leakProtectionStrict).toBe(false);
    expect(useAppStore.getState().toasts.some((toast) => toast.variant === "error")).toBe(false);
  });
});
