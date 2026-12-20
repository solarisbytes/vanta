import { beforeEach, describe, expect, it, vi } from "vitest";
import { MEMORY_HISTORY_LENGTH } from "../memoryHistory";
import { useAppStore } from "../useAppStore";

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
    // Top-level composite Selector has only subgroup members -> must NOT auto-switch to AirportB.
    expect(groups.find((g) => g.name === "PROXY")?.now).toBe("AirportA");
    // Leaf Selector should switch from SlowNode (220ms) to FastNode (35ms).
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
