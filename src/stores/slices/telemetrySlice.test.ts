import { beforeEach, describe, expect, it, vi } from "vitest";
import { MEMORY_HISTORY_LENGTH } from "../memoryHistory";
import { useAppStore } from "../useAppStore";
import type { ConnectionItem } from "@/types/vanta";

beforeEach(() => {
  useAppStore.setState({
    coreRunning: true,
    autoTesting: false,
    lastAutoTestAt: 0,
    autoSelectFastest: true,
    groups: [
      {
        name: "PROXY",
        type: "Selector",
        now: "AirportA",
        all: ["AirportA", "AirportB"],
      },
      {
        name: "AirportA",
        type: "Selector",
        now: "SlowNode",
        all: ["SlowNode", "FastNode"],
      },
      {
        name: "AirportB",
        type: "Selector",
        now: "OtherNode",
        all: ["OtherNode"],
      },
    ],
    nodes: {
      AirportA: { name: "AirportA", type: "Selector", udp: false, delay: 90 },
      AirportB: { name: "AirportB", type: "Selector", udp: false, delay: 10 },
      SlowNode: { name: "SlowNode", type: "Shadowsocks", udp: true, delay: 220 },
      FastNode: { name: "FastNode", type: "Shadowsocks", udp: true, delay: 35 },
      OtherNode: { name: "OtherNode", type: "Shadowsocks", udp: true, delay: 50 },
    },
  });
});

describe("telemetrySlice autoSelectFastest", () => {
  it("switches leaf-only Selector groups to fastest leaf while skipping subgroup-only Selectors", async () => {
    const testGroupDelay = vi.fn().mockResolvedValue(undefined);
    useAppStore.setState({ testGroupDelay });

    await useAppStore.getState().runAutoDelayTest("startup");

    const groups = useAppStore.getState().groups;
    expect(groups.find((g) => g.name === "PROXY")?.now).toBe("AirportA");
    expect(groups.find((g) => g.name === "AirportA")?.now).toBe("FastNode");
  });
});

describe("telemetrySlice memory history", () => {
  it("appends samples to the 60-point memory history", () => {
    useAppStore.setState({
      memoryHistory: Array.from({ length: MEMORY_HISTORY_LENGTH }, (_, i) => i),
    });

    useAppStore.getState().ingestMemory(999);

    const state = useAppStore.getState();
    expect(state.memoryBytes).toBe(999);
    expect(state.memoryHistory).toHaveLength(MEMORY_HISTORY_LENGTH);
    expect(state.memoryHistory[0]).toBe(1);
    expect(state.memoryHistory[59]).toBe(999);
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

describe("telemetrySlice connection merging", () => {
  it("drops stale closed copies when a connection is active again", () => {
    useAppStore.setState({
      connections: [connection("c1", { closed: true, upload: 10 })],
      totalUpload: 0,
      totalDownload: 0,
    });

    useAppStore.getState().ingestConnections({
      uploadTotal: 5,
      downloadTotal: 7,
      active: [connection("c1", { upload: 99 })],
    });

    const connections = useAppStore.getState().connections;
    expect(connections).toHaveLength(1);
    expect(connections[0].closed).toBeFalsy();
    expect(connections[0].upload).toBe(99);
  });

  it("deduplicates repeated closed connection ids", () => {
    useAppStore.setState({
      connections: [
        connection("c1"),
        connection("c2", { closed: true }),
        connection("c2", { closed: true }),
      ],
    });

    useAppStore.getState().ingestConnections({
      uploadTotal: 0,
      downloadTotal: 0,
      active: [],
    });

    expect(useAppStore.getState().connections.map((item) => item.id)).toEqual(["c1", "c2"]);
  });
});
