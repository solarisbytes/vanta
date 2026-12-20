import { beforeEach, describe, expect, it } from "vitest";
import type { RuntimeStatus } from "@/types/vanta";
import { useAppStore } from "../useAppStore";

function status(overrides: Partial<RuntimeStatus> = {}): RuntimeStatus {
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

function applyStatus(overrides: Partial<RuntimeStatus>): void {
  useAppStore.getState().applyRuntimeStatus(status(overrides));
}

beforeEach(() => {
  useAppStore.setState({
    serviceInstalled: false,
    serviceCompatible: true,
    serviceCoreOutdated: false,
    toasts: [],
    storageWarning: null,
  });
});

describe("applyRuntimeStatus service compatibility toast", () => {
  it("warns once when an outdated service is detected", () => {
    applyStatus({ serviceCompatible: false, serviceVersion: "0.5.0" });
    let toasts = useAppStore.getState().toasts;
    expect(toasts).toHaveLength(1);
    expect(toasts[0].title).toContain("服务模式需要重装");
    expect(toasts[0].variant).toBe("warning");

    applyStatus({ serviceCompatible: false, serviceVersion: "0.5.0" });
    expect(useAppStore.getState().toasts).toHaveLength(1);

    applyStatus({ serviceCompatible: true, serviceVersion: "0.5.1" });
    applyStatus({ serviceCompatible: false, serviceVersion: "0.5.0" });
    toasts = useAppStore.getState().toasts;
    expect(toasts).toHaveLength(2);
  });

  it("does not warn when the service is compatible or not installed", () => {
    applyStatus({ serviceCompatible: false, serviceInstalled: false });
    applyStatus({ serviceCompatible: true });
    expect(useAppStore.getState().toasts).toHaveLength(0);
  });
});

describe("applyRuntimeStatus memory history", () => {
  it("keeps samples within a session and clears them when the core stops or restarts", () => {
    const history = Array.from({ length: 60 }, () => 123);
    useAppStore.setState({
      coreRunning: true,
      coreStartedAt: 1_000,
      memoryBytes: 4096,
      memoryHistory: history,
    });

    // Same session: samples stay.
    applyStatus({ coreRunning: true, coreStartedAt: 1_000 });
    expect(useAppStore.getState().memoryBytes).toBe(4096);
    expect(useAppStore.getState().memoryHistory[59]).toBe(123);

    // Restart (new startedAt): the old core's samples are dropped.
    applyStatus({ coreRunning: true, coreStartedAt: 2_000 });
    expect(useAppStore.getState().memoryBytes).toBe(0);
    expect(useAppStore.getState().memoryHistory.every((value) => value === 0)).toBe(true);

    // Stop: samples are dropped as well.
    useAppStore.setState({ memoryBytes: 2048, memoryHistory: history });
    applyStatus({ coreRunning: false, coreStartedAt: null });
    expect(useAppStore.getState().memoryBytes).toBe(0);
    expect(useAppStore.getState().memoryHistory.every((value) => value === 0)).toBe(true);
  });
});

describe("tray speed default", () => {
  it("starts disabled", () => {
    expect(useAppStore.getState().traySpeed).toBe(false);
  });
});
