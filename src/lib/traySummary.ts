import type { ConnectionItem, ProxyMode, ProxyNode } from "@/types/vanta";
import { resolveCurrentExit } from "@/lib/currentExit";

export interface TrayProxySummary {
  nodeName: string | null;
  /** null = untested, 0 = timed out, positive = latency in ms */
  delayMs: number | null;
}

export const EMPTY_TRAY_SUMMARY: TrayProxySummary = { nodeName: null, delayMs: null };

/**
 * Keep the tray on the same "current exit" as the overview: the busiest
 * terminal proxy among active connections. The old "first group in profile
 * order" guess is intentionally gone — rule/global mode can have several
 * exits, and that guess often pointed at a group that carried no traffic.
 */
export function resolveTrayProxySummary(
  connections: ConnectionItem[],
  nodes: Record<string, ProxyNode>,
  mode: ProxyMode
): TrayProxySummary {
  if (mode === "direct") {
    return { nodeName: "DIRECT", delayMs: null };
  }

  const { mainExit, directConnectionCount } = resolveCurrentExit(connections);
  if (!mainExit) {
    return directConnectionCount > 0 ? { nodeName: "DIRECT", delayMs: null } : EMPTY_TRAY_SUMMARY;
  }

  const delay = nodes[mainExit.nodeName]?.delay;
  return {
    nodeName: mainExit.nodeName,
    delayMs:
      typeof delay === "number" && Number.isFinite(delay) ? Math.max(0, Math.round(delay)) : null,
  };
}
