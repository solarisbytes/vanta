import { beforeEach, describe, expect, it, vi } from "vitest";

const { selectMihomoProxy } = vi.hoisted(() => ({ selectMihomoProxy: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    isTauriRuntime: () => true,
    selectMihomoProxy,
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

function groupNow(): string | undefined {
  return useAppStore.getState().groups.find((group) => group.name === "PROXY")?.now;
}

beforeEach(() => {
  selectMihomoProxy.mockReset();
  useAppStore.setState({
    coreRunning: true,
    toasts: [],
    groups: [{ name: "PROXY", type: "Selector", now: "ORIGINAL", all: ["ORIGINAL", "A", "B"] }],
    globalGroup: null,
    nodes: {},
  });
});

describe("telemetrySlice selectProxy ordering", () => {
  it("does not roll back a newer selection when an older request rejects", async () => {
    const first = deferred<void>();
    selectMihomoProxy.mockReturnValueOnce(first.promise).mockResolvedValueOnce(undefined);

    const firstCall = useAppStore.getState().selectProxy("PROXY", "A");
    const secondCall = useAppStore.getState().selectProxy("PROXY", "B");
    expect(groupNow()).toBe("B");

    await secondCall;
    expect(groupNow()).toBe("B");

    first.reject(new Error("stale failure"));
    await firstCall;

    expect(groupNow()).toBe("B");
    const toasts = useAppStore.getState().toasts;
    expect(toasts.some((toast) => toast.variant === "error")).toBe(false);
    expect(toasts.filter((toast) => toast.variant === "success")).toHaveLength(1);
  });

  it("does not emit a second success toast for a superseded success", async () => {
    const first = deferred<void>();
    const second = deferred<void>();
    selectMihomoProxy.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);

    const firstCall = useAppStore.getState().selectProxy("PROXY", "A");
    const secondCall = useAppStore.getState().selectProxy("PROXY", "B");

    second.resolve(undefined);
    await secondCall;
    first.resolve(undefined);
    await firstCall;

    expect(groupNow()).toBe("B");
    expect(
      useAppStore.getState().toasts.filter((toast) => toast.variant === "success")
    ).toHaveLength(1);
  });

  it("rolls back to the previous selection when the latest request fails", async () => {
    selectMihomoProxy.mockRejectedValueOnce(new Error("switch failed"));

    await useAppStore.getState().selectProxy("PROXY", "A");

    expect(groupNow()).toBe("ORIGINAL");
    expect(useAppStore.getState().toasts.some((toast) => toast.variant === "error")).toBe(true);
  });

  it("optimistically updates and rolls back GLOBAL backed by globalGroup", async () => {
    const pending = deferred<void>();
    selectMihomoProxy.mockReturnValueOnce(pending.promise);
    useAppStore.setState({
      globalGroup: { name: "GLOBAL", type: "Selector", now: "DIRECT", all: ["DIRECT", "A"] },
    });

    const call = useAppStore.getState().selectProxy("GLOBAL", "A");
    expect(useAppStore.getState().globalGroup?.now).toBe("A");
    expect(selectMihomoProxy).toHaveBeenCalledWith("GLOBAL", "A");

    pending.reject(new Error("switch failed"));
    await call;

    expect(useAppStore.getState().globalGroup?.now).toBe("DIRECT");
    expect(useAppStore.getState().toasts.some((toast) => toast.variant === "error")).toBe(true);
  });
});
