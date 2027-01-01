import { beforeEach, describe, expect, it, vi } from "vitest";
import type { RuntimeStatus } from "@/types/vanta";

const mocks = vi.hoisted(() => ({
  installService: vi.fn(),
  syncTunEnabled: vi.fn(),
  syncLeakProtection: vi.fn(),
  syncProxyMode: vi.fn(),
  getRuntimeStatus: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    isTauriRuntime: () => true,
    installService: mocks.installService,
    syncTunEnabled: mocks.syncTunEnabled,
    syncLeakProtection: mocks.syncLeakProtection,
    syncProxyMode: mocks.syncProxyMode,
    getRuntimeStatus: mocks.getRuntimeStatus,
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

function runtimeStatus(overrides: Partial<RuntimeStatus> = {}): RuntimeStatus {
  return {
    coreRunning: false,
    coreVersion: "Mihomo",
    binaryFound: true,
    observedMode: "rule",
    desiredMode: "rule",
    systemProxy: false,
    tunEnabled: false,
    tunSupported: true,
    leakProtectionEnabled: false,
    serviceInstalled: true,
    serviceRunning: false,
    serviceVersion: "0.5.0",
    serviceCompatible: true,
    mixedPort: 7897,
    controllerAddr: "127.0.0.1:9097",
    ...overrides,
  };
}

beforeEach(() => {
  for (const mock of Object.values(mocks)) mock.mockReset();
  useAppStore.setState({
    serviceInstalled: false,
    serviceRunning: false,
    serviceCompatible: true,
    serviceCoreOutdated: false,
    serviceBusy: false,
    tunEnabled: false,
    tunSupported: true,
    leakProtectionEnabled: false,
    leakProtectionStrict: false,
    mode: "rule",
    desiredMode: "rule",
    toasts: [],
  });
});

describe("core service preflight ordering", () => {
  it("still enables TUN when another toggle arrives during service installation", async () => {
    const install = deferred<null>();
    mocks.installService.mockReturnValueOnce(install.promise);
    mocks.syncTunEnabled.mockResolvedValue(null);

    const firstCall = useAppStore.getState().toggleTun(true);
    const secondCall = useAppStore.getState().toggleTun(true);

    expect(mocks.installService).toHaveBeenCalledTimes(1);
    install.resolve(null);
    await Promise.all([firstCall, secondCall]);

    expect(mocks.syncTunEnabled).toHaveBeenCalledTimes(1);
    expect(mocks.syncTunEnabled).toHaveBeenCalledWith(true);
    expect(useAppStore.getState().tunEnabled).toBe(true);
  });

  it("still enables leak protection when another toggle arrives during service installation", async () => {
    const install = deferred<null>();
    mocks.installService.mockReturnValueOnce(install.promise);
    mocks.syncLeakProtection.mockResolvedValue(null);

    const firstCall = useAppStore.getState().toggleLeakProtection(true);
    const secondCall = useAppStore.getState().toggleLeakProtection(true);

    expect(mocks.installService).toHaveBeenCalledTimes(1);
    install.resolve(null);
    await Promise.all([firstCall, secondCall]);

    expect(mocks.syncLeakProtection).toHaveBeenCalledTimes(1);
    expect(mocks.syncLeakProtection).toHaveBeenCalledWith(true);
    expect(useAppStore.getState().leakProtectionEnabled).toBe(true);
    expect(useAppStore.getState().tunEnabled).toBe(true);
  });
});

describe("core failure resync", () => {
  it("applies the authoritative runtime status after a failed mode switch", async () => {
    mocks.syncProxyMode.mockRejectedValueOnce(new Error("mode failed"));
    mocks.getRuntimeStatus.mockResolvedValueOnce(
      runtimeStatus({ observedMode: "global", desiredMode: "global" })
    );

    await useAppStore.getState().setMode("global");

    expect(mocks.getRuntimeStatus).toHaveBeenCalledTimes(1);
    expect(useAppStore.getState().mode).toBe("global");
    expect(useAppStore.getState().desiredMode).toBe("global");
    expect(useAppStore.getState().toasts.some((toast) => toast.variant === "error")).toBe(true);
  });
});
