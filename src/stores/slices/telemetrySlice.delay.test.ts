import { beforeEach, describe, expect, it, vi } from "vitest";

const { testMihomoNodeDelay, testMihomoGroupDelay } = vi.hoisted(() => ({
  testMihomoNodeDelay: vi.fn(),
  testMihomoGroupDelay: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    isTauriRuntime: () => true,
    testMihomoNodeDelay,
    testMihomoGroupDelay,
  };
});

import { useAppStore } from "../useAppStore";

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

beforeEach(() => {
  testMihomoNodeDelay.mockReset();
  testMihomoGroupDelay.mockReset();
  useAppStore.setState({
    coreRunning: true,
    groups: [
      { name: "G1", type: "Selector", now: "A", all: ["A", "Shared"] },
      { name: "G2", type: "Selector", now: "Shared", all: ["Shared"] },
    ],
    nodes: {
      A: { name: "A", type: "Shadowsocks", udp: true, delay: 100, testing: false },
      Shared: { name: "Shared", type: "Shadowsocks", udp: true, delay: 200, testing: false },
    },
    toasts: [],
  });
});

describe("delay test ordering", () => {
  it("ignores a stale slower single-node result", async () => {
    const first = deferred<number>();
    const second = deferred<number>();
    testMihomoNodeDelay.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    const run1 = useAppStore.getState().testNodeDelay("A");
    const run2 = useAppStore.getState().testNodeDelay("A");

    second.resolve(30);
    await run2;
    first.resolve(500);
    await run1;

    expect(useAppStore.getState().nodes.A.delay).toBe(30);
    expect(useAppStore.getState().nodes.A.testing).toBe(false);
  });

  it("does not clear testing state owned by a newer overlapping group run", async () => {
    const g1Run = deferred<Record<string, number>>();
    const g2Run = deferred<Record<string, number>>();
    testMihomoGroupDelay.mockReturnValueOnce(g1Run.promise).mockReturnValueOnce(g2Run.promise);

    const first = useAppStore.getState().testGroupDelay("G1", { silent: true });
    const second = useAppStore.getState().testGroupDelay("G2", { silent: true });

    g2Run.resolve({ Shared: 55 });
    await second;
    expect(useAppStore.getState().nodes.Shared).toMatchObject({ delay: 55, testing: false });

    g1Run.resolve({ Shared: 999, A: 111 });
    await first;
    expect(useAppStore.getState().nodes.Shared.delay).toBe(55);
    expect(useAppStore.getState().nodes.A.delay).toBe(111);
  });
});
