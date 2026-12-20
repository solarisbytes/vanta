import type { ConnectionItem } from "@/types/vanta";

export const FLOW_UNKNOWN_PROCESS_KEY = "__unknown_process__";
export const FLOW_HUB_KEY = "hub";

export interface FlowRate {
  down: number;
  up: number;
  count: number;
}

export interface FlowIngressNode extends FlowRate {
  key: string;
  process: string;
  kind: "process" | "unknown";
}

export interface FlowRuleNode extends FlowRate {
  key: string;
  ruleType: string;
  rulePayload: string;
  egressKey: string;
}

export interface FlowEgressNode extends FlowRate {
  key: string;
  nodeName: string;
}

export interface FlowRoute {
  id: string;
  conn: ConnectionItem;
  ingressKey: string;
  ruleKey: string;
  egressKey: string;
}

export interface FlowModel {
  ingress: FlowIngressNode[];
  rules: FlowRuleNode[];
  egress: FlowEgressNode[];
  routes: FlowRoute[];
  totalDown: number;
  totalUp: number;
  activeCount: number;
  /** True when at least one active connection carries a resolved process name. */
  hasProcessInfo: boolean;
}

export interface FlowHighlight {
  nodes: Set<string>;
  lanes: Set<string>;
}

/** Lane ids are deterministic so hover/selection can highlight without rebuilding lanes. */
export const flowLaneId = {
  ingress: (ingressKey: string) => `in|${ingressKey}`,
  hubRule: (ruleKey: string) => `hr|${ruleKey}`,
  ruleEgress: (ruleKey: string) => `re|${ruleKey}`,
};

interface IngressIdentity {
  key: string;
  process: string;
  kind: FlowIngressNode["kind"];
}

function ingressIdentity(conn: ConnectionItem): IngressIdentity {
  const process = (conn.process ?? "").trim();
  if (!process) {
    return { key: FLOW_UNKNOWN_PROCESS_KEY, process: "", kind: "unknown" };
  }
  return { key: `p|${process}`, process, kind: "process" };
}

function ruleIdentity(conn: ConnectionItem): {
  key: string;
  ruleType: string;
  rulePayload: string;
} {
  const ruleType = (conn.rule ?? "").trim() || "MATCH";
  const rulePayload = (conn.rulePayload ?? "").trim();
  return { key: `r|${ruleType}\u0000${rulePayload}`, ruleType, rulePayload };
}

function egressIdentity(conn: ConnectionItem): { key: string; nodeName: string } {
  // Mihomo reports `chains` node-first; the first hop is the actual outbound.
  const nodeName = (conn.chains?.[0] ?? "").trim() || "—";
  return { key: `e|${nodeName}`, nodeName };
}

function accumulate(node: FlowRate, down: number, up: number) {
  node.down += down;
  node.up += up;
  node.count += 1;
}

/**
 * Stable display order: nodes that were already shown keep their previous
 * positions so fluctuating rates never reshuffle the columns, and new nodes
 * append alphabetically. Entries with a fallback flag (unknown process) sort
 * after real ones.
 */
function orderColumn<T extends { key: string }>(
  nodes: T[],
  previousOrder: string[] | undefined,
  isFallback: (node: T) => boolean = () => false
): T[] {
  const rank = new Map<string, number>();
  previousOrder?.forEach((key, index) => {
    if (!rank.has(key)) rank.set(key, index);
  });
  return [...nodes].sort((a, b) => {
    const fallbackDiff = Number(isFallback(a)) - Number(isFallback(b));
    if (fallbackDiff !== 0) return fallbackDiff;
    const rankA = rank.get(a.key);
    const rankB = rank.get(b.key);
    if (rankA != null && rankB != null) return rankA - rankB;
    if (rankA != null) return -1;
    if (rankB != null) return 1;
    return a.key < b.key ? -1 : a.key > b.key ? 1 : 0;
  });
}

/**
 * Aggregates active connections into the three flow layers
 * (ingress process → matched rule → egress node) plus the concrete routes
 * behind them, so the view can both draw pipes and list real connections.
 */
export function buildFlowModel(
  connections: ConnectionItem[],
  previous?: FlowModel | null
): FlowModel {
  const active = connections.filter((conn) => !conn.closed);
  const previousIngressKeys = previous?.ingress.map((node) => node.key);
  const previousRuleKeys = previous?.rules.map((rule) => rule.key);
  const previousEgressKeys = previous?.egress.map((node) => node.key);

  const ingressMap = new Map<string, FlowIngressNode>();
  const ruleMap = new Map<string, FlowRuleNode>();
  const egressMap = new Map<string, FlowEgressNode>();
  const routes: FlowRoute[] = [];
  let totalDown = 0;
  let totalUp = 0;
  let hasProcessInfo = false;

  for (const conn of active) {
    const ingress = ingressIdentity(conn);
    const rule = ruleIdentity(conn);
    const egress = egressIdentity(conn);

    let ingressNode = ingressMap.get(ingress.key);
    if (!ingressNode) {
      ingressNode = {
        key: ingress.key,
        process: ingress.process,
        kind: ingress.kind,
        down: 0,
        up: 0,
        count: 0,
      };
      ingressMap.set(ingress.key, ingressNode);
      if (ingress.kind === "process") hasProcessInfo = true;
    }

    let ruleNode = ruleMap.get(rule.key);
    if (!ruleNode) {
      ruleNode = {
        key: rule.key,
        ruleType: rule.ruleType,
        rulePayload: rule.rulePayload,
        egressKey: egress.key,
        down: 0,
        up: 0,
        count: 0,
      };
      ruleMap.set(rule.key, ruleNode);
    }

    let egressNode = egressMap.get(egress.key);
    if (!egressNode) {
      egressNode = {
        key: egress.key,
        nodeName: egress.nodeName,
        down: 0,
        up: 0,
        count: 0,
      };
      egressMap.set(egress.key, egressNode);
    }

    const down = Math.max(0, conn.downloadSpeed || 0);
    const up = Math.max(0, conn.uploadSpeed || 0);
    totalDown += down;
    totalUp += up;
    accumulate(ingressNode, down, up);
    accumulate(ruleNode, down, up);
    accumulate(egressNode, down, up);

    routes.push({
      id: conn.id,
      conn,
      ingressKey: ingress.key,
      ruleKey: rule.key,
      egressKey: egress.key,
    });
  }

  const ingress = orderColumn(
    [...ingressMap.values()],
    previousIngressKeys,
    (node) => node.kind !== "process"
  );
  const rules = orderColumn([...ruleMap.values()], previousRuleKeys);
  const egress = orderColumn([...egressMap.values()], previousEgressKeys);

  return {
    ingress,
    rules,
    egress,
    routes,
    totalDown,
    totalUp,
    activeCount: active.length,
    hasProcessInfo,
  };
}

/**
 * Hovering any node lights every lane that actually carries its traffic:
 * all ingress→core, core→rule and rule→egress segments touched by the
 * connections routed through that node.
 */
export function highlightForFlowNode(model: FlowModel, nodeKey: string): FlowHighlight {
  const nodes = new Set<string>([nodeKey, FLOW_HUB_KEY]);
  const lanes = new Set<string>();
  for (const route of model.routes) {
    if (route.ingressKey !== nodeKey && route.ruleKey !== nodeKey && route.egressKey !== nodeKey) {
      continue;
    }
    nodes.add(route.ingressKey);
    nodes.add(route.ruleKey);
    nodes.add(route.egressKey);
    lanes.add(flowLaneId.ingress(route.ingressKey));
    lanes.add(flowLaneId.hubRule(route.ruleKey));
    lanes.add(flowLaneId.ruleEgress(route.ruleKey));
  }
  return { nodes, lanes };
}

/** Route record for a concrete connection id (used by the dock's detail view). */
export function flowRouteForConnection(model: FlowModel, connId: string): FlowRoute | null {
  return model.routes.find((route) => route.id === connId) ?? null;
}

/** Highlight just the single path a concrete connection takes. */
export function highlightForFlowRoute(route: FlowRoute): FlowHighlight {
  return {
    nodes: new Set([route.ingressKey, route.ruleKey, route.egressKey, FLOW_HUB_KEY]),
    lanes: new Set([
      flowLaneId.ingress(route.ingressKey),
      flowLaneId.hubRule(route.ruleKey),
      flowLaneId.ruleEgress(route.ruleKey),
    ]),
  };
}

/** Connections routed through a node, busiest first (feeds the node panel). */
export function connectionsForFlowNode(model: FlowModel, nodeKey: string): ConnectionItem[] {
  return model.routes
    .filter(
      (route) =>
        route.ingressKey === nodeKey || route.ruleKey === nodeKey || route.egressKey === nodeKey
    )
    .map((route) => route.conn)
    .sort((a, b) => {
      // Cumulative bytes barely move between snapshots, so rows stay put
      // instead of reshuffling with live speed.
      const totalDiff = b.download + b.upload - (a.download + a.upload);
      if (totalDiff !== 0) return totalDiff;
      return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
    });
}
