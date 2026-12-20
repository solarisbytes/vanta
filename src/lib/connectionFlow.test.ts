import { describe, expect, it } from "vitest";
import {
  buildFlowModel,
  connectionsForFlowNode,
  flowRouteForConnection,
  highlightForFlowRoute,
  FLOW_UNKNOWN_PROCESS_KEY,
  flowLaneId,
  highlightForFlowNode,
} from "@/lib/connectionFlow";
import type { ConnectionItem } from "@/types/vanta";

function makeConn(overrides: Partial<ConnectionItem> & { id: string }): ConnectionItem {
  return {
    host: "example.com:443",
    network: "tcp",
    type: "HTTPS",
    sourceIP: "127.0.0.1:50000",
    destinationIP: "1.1.1.1",
    rule: "MATCH",
    rulePayload: "",
    chains: ["DIRECT"],
    upload: 0,
    download: 0,
    uploadSpeed: 0,
    downloadSpeed: 0,
    startTime: 0,
    ...overrides,
  };
}

describe("buildFlowModel", () => {
  it("ignores closed connections", () => {
    const model = buildFlowModel([
      makeConn({ id: "a", downloadSpeed: 100 }),
      makeConn({ id: "b", downloadSpeed: 900, closed: true }),
    ]);
    expect(model.activeCount).toBe(1);
    expect(model.totalDown).toBe(100);
    expect(model.routes.map((route) => route.id)).toEqual(["a"]);
  });

  it("collapses connections without a process into one unknown ingress", () => {
    const model = buildFlowModel([
      makeConn({ id: "a", downloadSpeed: 100 }),
      makeConn({ id: "b", process: "", downloadSpeed: 300 }),
    ]);
    expect(model.ingress).toHaveLength(1);
    expect(model.ingress[0]).toMatchObject({
      key: FLOW_UNKNOWN_PROCESS_KEY,
      kind: "unknown",
      down: 400,
      count: 2,
    });
    expect(model.hasProcessInfo).toBe(false);
  });

  it("groups by process and aggregates rule + egress rates", () => {
    const model = buildFlowModel([
      makeConn({
        id: "a",
        process: "Chrome",
        rule: "DOMAIN-SUFFIX",
        rulePayload: "github.com",
        chains: ["🇭🇰 香港 01", "🚀 节点选择"],
        downloadSpeed: 600,
        uploadSpeed: 50,
      }),
      makeConn({
        id: "b",
        process: "Chrome",
        rule: "DOMAIN-SUFFIX",
        rulePayload: "github.com",
        chains: ["🇭🇰 香港 01", "🚀 节点选择"],
        downloadSpeed: 400,
        uploadSpeed: 30,
      }),
    ]);
    expect(model.hasProcessInfo).toBe(true);
    expect(model.ingress[0]).toMatchObject({ process: "Chrome", down: 1000, up: 80, count: 2 });
    expect(model.rules[0]).toMatchObject({
      ruleType: "DOMAIN-SUFFIX",
      rulePayload: "github.com",
      down: 1000,
      up: 80,
      count: 2,
    });
    expect(model.egress[0]).toMatchObject({ nodeName: "🇭🇰 香港 01", down: 1000, up: 80 });
  });

  it("shows every distinct ingress, rule and egress without collapsing", () => {
    const connections: ConnectionItem[] = [];
    const total = 12;
    for (let index = 0; index < total; index += 1) {
      connections.push(
        makeConn({
          id: `conn-${index}`,
          process: `App-${index}`,
          rule: "DOMAIN-SUFFIX",
          rulePayload: `site-${index}.com`,
          chains: [`node-${index}`],
          downloadSpeed: (total - index) * 1000,
        })
      );
    }
    const model = buildFlowModel(connections);

    expect(model.ingress).toHaveLength(total);
    expect(model.rules).toHaveLength(total);
    expect(model.egress).toHaveLength(total);
    expect(model.ingress.every((node) => node.kind === "process")).toBe(true);
    expect(model.routes.map((route) => route.id)).toEqual(connections.map((conn) => conn.id));
    expect(model.routes.every((route) => route.ruleKey.endsWith(".com"))).toBe(true);
  });

  it("orders columns deterministically regardless of input order", () => {
    const connections = [
      makeConn({
        id: "1",
        process: "Zed",
        rulePayload: "b.com",
        chains: ["node-b"],
        downloadSpeed: 500,
      }),
      makeConn({
        id: "2",
        process: "Alpha",
        rulePayload: "a.com",
        chains: ["node-a"],
        downloadSpeed: 500,
      }),
      makeConn({
        id: "3",
        process: "Mid",
        rulePayload: "c.com",
        chains: ["node-c"],
        downloadSpeed: 500,
      }),
    ];
    const forward = buildFlowModel(connections);
    const reversed = buildFlowModel([...connections].reverse());

    expect(forward.ingress.map((node) => node.process)).toEqual(["Alpha", "Mid", "Zed"]);
    expect(reversed.ingress.map((node) => node.process)).toEqual(["Alpha", "Mid", "Zed"]);
    expect(forward.rules.map((rule) => rule.rulePayload)).toEqual(["a.com", "b.com", "c.com"]);
    expect(forward.egress.map((node) => node.nodeName)).toEqual(["node-a", "node-b", "node-c"]);
  });
});

describe("stable flow order", () => {
  const buildApps = (rates: number[]) =>
    rates.map((rate, index) =>
      makeConn({
        id: `c${index}`,
        process: `App-${index}`,
        rule: "DOMAIN-SUFFIX",
        rulePayload: `site-${index}.com`,
        chains: [`node-${index}`],
        downloadSpeed: rate,
      })
    );

  it("keeps every process listed and in place while rates fluctuate", () => {
    const first = buildFlowModel(buildApps([5000, 4000, 3000, 2000, 100]));
    expect(first.ingress.map((node) => node.process)).toEqual([
      "App-0",
      "App-1",
      "App-2",
      "App-3",
      "App-4",
    ]);

    // Rates reshuffle hugely, but no node is dropped and order stays put.
    const next = buildFlowModel(buildApps([100, 5000, 9000, 2000, 4000]), first);
    expect(next.ingress.map((node) => node.process)).toEqual([
      "App-0",
      "App-1",
      "App-2",
      "App-3",
      "App-4",
    ]);
  });

  it("keeps existing node order when new nodes appear", () => {
    const base = [
      makeConn({
        id: "1",
        process: "App",
        rulePayload: "b.com",
        chains: ["node"],
        downloadSpeed: 100,
      }),
      makeConn({
        id: "2",
        process: "App",
        rulePayload: "d.com",
        chains: ["node"],
        downloadSpeed: 100,
      }),
    ];
    const first = buildFlowModel(base);
    expect(first.rules.map((rule) => rule.rulePayload)).toEqual(["b.com", "d.com"]);

    const withNew = [
      ...base,
      makeConn({
        id: "3",
        process: "App",
        rulePayload: "a.com",
        chains: ["node"],
        downloadSpeed: 100,
      }),
      makeConn({
        id: "4",
        process: "App",
        rulePayload: "c.com",
        chains: ["node"],
        downloadSpeed: 100,
      }),
    ];
    const next = buildFlowModel(withNew, first);
    // Previously visible rules keep their positions; new ones append after them.
    expect(next.rules.map((rule) => rule.rulePayload)).toEqual([
      "b.com",
      "d.com",
      "a.com",
      "c.com",
    ]);
  });
});

describe("highlightForFlowNode", () => {
  const model = buildFlowModel([
    makeConn({
      id: "a",
      process: "Chrome",
      rule: "DOMAIN-SUFFIX",
      rulePayload: "github.com",
      chains: ["🇭🇰 香港 01"],
      downloadSpeed: 100,
    }),
    makeConn({
      id: "b",
      process: "Chrome",
      rule: "GEOIP",
      rulePayload: "CN",
      chains: ["DIRECT"],
      downloadSpeed: 100,
    }),
    makeConn({
      id: "c",
      process: "Terminal",
      rule: "DOMAIN-SUFFIX",
      rulePayload: "github.com",
      chains: ["🇭🇰 香港 01"],
      downloadSpeed: 100,
    }),
  ]);

  it("lights the whole app path when hovering an ingress", () => {
    const highlight = highlightForFlowNode(model, "p|Chrome");
    expect([...highlight.nodes].sort()).toEqual(
      [
        "e|DIRECT",
        "e|🇭🇰 香港 01",
        "hub",
        "p|Chrome",
        "r|DOMAIN-SUFFIX\u0000github.com",
        "r|GEOIP\u0000CN",
      ].sort()
    );
    expect(highlight.lanes.has(flowLaneId.ingress("p|Chrome"))).toBe(true);
    expect(highlight.lanes.has(flowLaneId.ingress("p|Terminal"))).toBe(false);
    expect(highlight.lanes.has(flowLaneId.hubRule("r|DOMAIN-SUFFIX\u0000github.com"))).toBe(true);
    expect(highlight.lanes.has(flowLaneId.ruleEgress("r|GEOIP\u0000CN"))).toBe(true);
  });

  it("lights every ingress feeding a rule and its egress when hovering a rule", () => {
    const highlight = highlightForFlowNode(model, "r|DOMAIN-SUFFIX\u0000github.com");
    expect(highlight.nodes.has("p|Chrome")).toBe(true);
    expect(highlight.nodes.has("p|Terminal")).toBe(true);
    expect(highlight.nodes.has("p|Terminal") && highlight.nodes.has("e|🇭🇰 香港 01")).toBe(true);
    expect(highlight.nodes.has("r|GEOIP\u0000CN")).toBe(false);
    expect(highlight.lanes.has(flowLaneId.ingress("p|Terminal"))).toBe(true);
    expect(highlight.lanes.has(flowLaneId.ruleEgress("r|DOMAIN-SUFFIX\u0000github.com"))).toBe(
      true
    );
  });

  it("lights all rules headed to an egress", () => {
    const highlight = highlightForFlowNode(model, "e|🇭🇰 香港 01");
    expect(highlight.nodes.has("p|Chrome")).toBe(true);
    expect(highlight.nodes.has("p|Terminal")).toBe(true);
    expect(highlight.nodes.has("r|GEOIP\u0000CN")).toBe(false);
    expect(highlight.lanes.has(flowLaneId.hubRule("r|DOMAIN-SUFFIX\u0000github.com"))).toBe(true);
  });
});

describe("flowRouteForConnection / highlightForFlowRoute", () => {
  it("highlights only the concrete connection's path", () => {
    const model = buildFlowModel([
      makeConn({
        id: "a",
        process: "Chrome",
        rule: "DOMAIN-SUFFIX",
        rulePayload: "github.com",
        chains: ["🇭🇰 香港 01"],
        downloadSpeed: 100,
      }),
      makeConn({
        id: "b",
        process: "Chrome",
        rule: "GEOIP",
        rulePayload: "CN",
        chains: ["DIRECT"],
        downloadSpeed: 100,
      }),
      makeConn({
        id: "c",
        process: "Terminal",
        rule: "DOMAIN-SUFFIX",
        rulePayload: "github.com",
        chains: ["🇭🇰 香港 01"],
        downloadSpeed: 100,
      }),
    ]);

    const route = flowRouteForConnection(model, "a");
    expect(route).not.toBeNull();
    if (!route) return;
    const highlight = highlightForFlowRoute(route);
    expect([...highlight.nodes].sort()).toEqual(
      ["hub", "p|Chrome", "r|DOMAIN-SUFFIX\u0000github.com", "e|🇭🇰 香港 01"].sort()
    );
    expect(highlight.lanes.has(flowLaneId.ingress("p|Chrome"))).toBe(true);
    expect(highlight.lanes.has(flowLaneId.ruleEgress("r|GEOIP\u0000CN"))).toBe(false);
    expect(highlight.lanes.has(flowLaneId.ingress("p|Terminal"))).toBe(false);
    expect(flowRouteForConnection(model, "missing")).toBeNull();
  });
});

describe("connectionsForFlowNode", () => {
  it("orders rows by cumulative traffic so live speeds do not reshuffle them", () => {
    const model = buildFlowModel([
      makeConn({
        id: "slow",
        process: "Chrome",
        chains: ["node"],
        download: 100,
        downloadSpeed: 9_000,
      }),
      makeConn({
        id: "fast",
        process: "Chrome",
        chains: ["node"],
        download: 900,
        downloadSpeed: 1,
      }),
      makeConn({ id: "other", process: "Terminal", chains: ["node"], download: 500 }),
    ]);
    const chrome = connectionsForFlowNode(model, "p|Chrome");
    expect(chrome.map((conn) => conn.id)).toEqual(["fast", "slow"]);
    const egress = connectionsForFlowNode(model, "e|node");
    expect(egress.map((conn) => conn.id)).toEqual(["fast", "other", "slow"]);
  });
});
