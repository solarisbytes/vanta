import { beforeEach, describe, expect, it, vi } from "vitest";

const { selectMihomoProxy, closeMihomoConnection, closeAllMihomoConnections } = vi.hoisted(() => ({
  selectMihomoProxy: vi.fn(),
  closeMihomoConnection: vi.fn(),
  closeAllMihomoConnections: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    isTauriRuntime: () => true,
    selectMihomoProxy,
    closeMihomoConnection,
    closeAllMihomoConnections,
  };
});

import { useAppStore } from "../useAppStore";
import type { ConnectionItem } from "@/types/vanta";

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
  closeMihomoConnection.mockReset();
  closeAllMihomoConnections.mockReset();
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

function connection(id: string, overrides: Partial<ConnectionItem> = {}): ConnectionItem {
  return {
    id,
    host: `${id}.example.com:443`,
    network: "tcp",
    type: "HTTPS",
    sourceIP: "127.0.0.1:1234",
    destinationIP: "203.0.113.10",
    rule: "MATCH",
    rulePayload: "",
    chains: ["PROXY"],
    upload: 1,
    download: 2,
    uploadSpeed: 3,
    downloadSpeed: 4,
    startTime: 10,
    ...overrides,
  };
}

describe("telemetrySlice connection close rollback", () => {
  it("restores a connection when closing it fails", async () => {
    closeMihomoConnection.mockRejectedValueOnce(new Error("close failed"));
    useAppStore.setState({ coreRunning: true, connections: [connection("c1")], toasts: [] });

    const pending = useAppStore.getState().closeConnection("c1");
    expect(useAppStore.getState().connections[0].closed).toBe(true);

    await pending;

    const restored = useAppStore.getState().connections[0];
    expect(restored.closed).toBeFalsy();
    expect(restored.uploadSpeed).toBe(3);
    expect(restored.downloadSpeed).toBe(4);
    expect(useAppStore.getState().toasts.some((toast) => toast.variant === "error")).toBe(true);
  });

  it("restores active connections when closing all fails", async () => {
    closeAllMihomoConnections.mockRejectedValueOnce(new Error("close all failed"));
    useAppStore.setState({
      coreRunning: true,
      connections: [
        connection("c1"),
        connection("c2", { closed: true, uploadSpeed: 0, downloadSpeed: 0 }),
      ],
      toasts: [],
    });

    await useAppStore.getState().closeAllConnections();

    const connections = useAppStore.getState().connections;
    expect(connections.find((item) => item.id === "c1")?.closed).toBeFalsy();
    expect(connections.find((item) => item.id === "c1")?.uploadSpeed).toBe(3);
    expect(connections.find((item) => item.id === "c2")?.closed).toBe(true);
    expect(useAppStore.getState().toasts.some((toast) => toast.variant === "error")).toBe(true);
  });
});
