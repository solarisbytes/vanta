import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  getMihomoProxies: vi.fn(),
  getMihomoRules: vi.fn(),
  getMihomoProxyProviders: vi.fn(),
  testMihomoNodeDelay: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    isTauriRuntime: () => true,
    getMihomoProxies: mocks.getMihomoProxies,
    getMihomoRules: mocks.getMihomoRules,
    getMihomoProxyProviders: mocks.getMihomoProxyProviders,
    testMihomoNodeDelay: mocks.testMihomoNodeDelay,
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

function node(name: string) {
  return { name, type: "Shadowsocks", udp: true, delay: 0 };
}

beforeEach(() => {
  for (const mock of Object.values(mocks)) mock.mockReset();
  mocks.getMihomoRules.mockResolvedValue([]);
  mocks.getMihomoProxyProviders.mockResolvedValue([]);
  useAppStore.setState({
    coreRunning: true,
    toasts: [],
    nodes: {},
    groups: [],
    globalGroup: null,
  });
});

describe("telemetrySlice sequence state", () => {
  it("ignores a stale delay result after a node disappears and returns", async () => {
    mocks.getMihomoProxies.mockResolvedValueOnce({
      groups: [],
      nodes: { Old: node("Old") },
      globalGroup: null,
    });
    await useAppStore.getState().syncMihomoData();

    const stale = deferred<number>();
    mocks.testMihomoNodeDelay.mockReturnValueOnce(stale.promise);
    const staleCall = useAppStore.getState().testNodeDelay("Old");

    mocks.getMihomoProxies.mockResolvedValueOnce({
      groups: [],
      nodes: { Other: node("Other") },
      globalGroup: null,
    });
    await useAppStore.getState().syncMihomoData();

    mocks.getMihomoProxies.mockResolvedValueOnce({
      groups: [],
      nodes: { Old: node("Old") },
      globalGroup: null,
    });
    await useAppStore.getState().syncMihomoData();

    const fresh = deferred<number>();
    mocks.testMihomoNodeDelay.mockReturnValueOnce(fresh.promise);
    const freshCall = useAppStore.getState().testNodeDelay("Old");

    stale.resolve(111);
    await staleCall;
    expect(useAppStore.getState().nodes.Old?.delay).toBe(0);
    expect(useAppStore.getState().nodes.Old?.testing).toBe(true);

    fresh.resolve(222);
    await freshCall;
    expect(useAppStore.getState().nodes.Old?.delay).toBe(222);
    expect(useAppStore.getState().nodes.Old?.testing).toBe(false);
  });
});
