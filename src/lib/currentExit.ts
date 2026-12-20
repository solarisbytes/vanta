import type { ConnectionItem } from "@/types/vanta";

const NON_PROXY_CHAIN_TARGETS = new Set(["DIRECT", "REJECT", "REJECT-DROP", "PASS", "COMPATIBLE"]);

export interface MainExit {
  /** Terminal proxy that carries the traffic. */
  nodeName: string;

  /** Innermost policy group on the connection's chain, when reported. */
  groupName: string;
  connectionCount: number;
  throughput: number;
  lastStart: number;
}

export interface CurrentExitSummary {
  /** The busiest concrete proxy exit among active connections. */
  mainExit: MainExit | null;
  directConnectionCount: number;
  activeConnectionCount: number;
}

/**
 * Resolve the exit shown by the overview's "current exit" headline. Rule mode
 * has no single current policy group, so rank the terminal proxies actually
 * used by active connections by live throughput (then connection count, then
 * the most recently started connection).
 *
 * The tray consumes the same result so both surfaces always name the same exit.
 */
export function resolveCurrentExit(connections: ConnectionItem[]): CurrentExitSummary {
  const exitStats = new Map<string, MainExit>();
  let activeConnectionCount = 0;
  let directConnectionCount = 0;

  for (const connection of connections) {
    if (connection.closed) continue;
    activeConnectionCount += 1;

    const terminal = connection.chains?.[0]?.trim();
    if (!terminal) continue;
    if (terminal === "DIRECT") {
      directConnectionCount += 1;
      continue;
    }
    if (NON_PROXY_CHAIN_TARGETS.has(terminal)) continue;

    const groupName =
      connection.chains
        ?.slice(1)
        .map((name) => name?.trim())
        .find(Boolean) ?? "";
    const exitStat = exitStats.get(terminal) ?? {
      nodeName: terminal,
      groupName,
      connectionCount: 0,
      throughput: 0,
      lastStart: 0,
    };
    if (!exitStat.groupName && groupName) exitStat.groupName = groupName;
    exitStat.connectionCount += 1;
    exitStat.throughput += (connection.downloadSpeed ?? 0) + (connection.uploadSpeed ?? 0);
    exitStat.lastStart = Math.max(exitStat.lastStart, connection.startTime ?? 0);
    exitStats.set(terminal, exitStat);
  }

  const mainExit =
    [...exitStats.values()].sort(
      (a, b) =>
        b.throughput - a.throughput ||
        b.connectionCount - a.connectionCount ||
        b.lastStart - a.lastStart
    )[0] ?? null;

  return { mainExit, directConnectionCount, activeConnectionCount };
}
