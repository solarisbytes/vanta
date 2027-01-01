import type { StateCreator } from "zustand";
import { desktopActionAvailable } from "@/stores/runtimeGuards";
import i18n from "@/i18n";
import { createUniqueId, formatClockTime } from "@/lib/format";
import { showErrorToast } from "@/lib/toast";
import {
  clearLogs as ipcClearLogs,
  closeAllMihomoConnections,
  closeMihomoConnection,
  getMihomoProxies,
  getMihomoProxyProviders,
  getMihomoRules,
  healthcheckMihomoProxyProvider,
  isTauriRuntime,
  selectMihomoProxy,
  testMihomoGroupDelay,
  testMihomoNodeDelay,
  unfixMihomoProxyGroup,
  updateMihomoProxyProvider,
} from "@/services/tauri";
import type { ConnectionItem, LogEntry } from "@/types/vanta";
import type { AppState, TelemetrySliceState } from "../appState";
import {
  createInitialMemory,
  createInitialTraffic,
  INITIAL_CONNECTIONS,
  INITIAL_GROUPS,
  INITIAL_LOGS,
  INITIAL_NODES,
  INITIAL_RULES,
} from "../demoData";
import { appendMemorySample, emptyMemoryHistory } from "../memoryHistory";

// Throttle window for startup/page-enter auto delay tests.
const AUTO_TEST_TRIGGER_GAP_MS = 5 * 60 * 1000;
// Only test Selector groups; url-test/fallback/load-balance are probed by Mihomo itself.
const AUTO_TEST_GROUP_TYPES = new Set(["Selector"]);

function inferCoreLogLevel(line: string): LogEntry["level"] {
  const lower = line.toLowerCase();
  if (lower.includes("error") || lower.includes("[stderr]")) return "error";
  if (lower.includes("warn")) return "warning";
  if (lower.includes("debug")) return "debug";
  return "info";
}

function appendLogEntry(
  logs: LogEntry[],
  prefix: string,
  level: LogEntry["level"],
  payload: string
): LogEntry[] {
  const entry: LogEntry = {
    id: createUniqueId(prefix),
    timestamp: formatClockTime(new Date()),
    level,
    payload,
  };
  return [entry, ...logs].slice(0, 500);
}

let syncMihomoSeq = 0;
let telemetryRequestSeq = 0;
// Newest proxy-selection request per group. A slow failure from an older
// request must not roll back a newer selection for the same group.
const proxySelectionSeqByGroup = new Map<string, number>();
const nodeDelaySeqByName = new Map<string, number>();
const groupDelaySeqByName = new Map<string, number>();

function markConnectionClosed(connection: ConnectionItem): ConnectionItem {
  return { ...connection, closed: true, uploadSpeed: 0, downloadSpeed: 0 };
}

function restoreConnectionFields(
  connection: ConnectionItem,
  original: ConnectionItem
): ConnectionItem {
  return {
    ...connection,
    closed: original.closed,
    uploadSpeed: original.uploadSpeed,
    downloadSpeed: original.downloadSpeed,
  };
}

function applyProxySelection(
  state: Pick<AppState, "groups" | "globalGroup">,
  groupName: string,
  nodeName: string
): Pick<AppState, "groups" | "globalGroup"> {
  const isGlobalGroup = groupName === "GLOBAL";
  return {
    groups: state.groups.map((group) =>
      group.name === groupName ? { ...group, now: nodeName } : group
    ),
    globalGroup:
      isGlobalGroup && state.globalGroup !== null
        ? { ...state.globalGroup, now: nodeName }
        : state.globalGroup,
  };
}

export const createTelemetrySlice: StateCreator<AppState, [], [], TelemetrySliceState> = (
  set,
  get
) => ({
  ...(import.meta.env.DEV && !isTauriRuntime()
    ? {
        trafficHistory: createInitialTraffic(),
        currentUpload: 112_000,
        currentDownload: 1_480_000,
        memoryBytes: 38 * 1024 * 1024,
        memoryHistory: createInitialMemory(),
        totalUpload: 428 * 1024 * 1024,
        totalDownload: 3.62 * 1024 * 1024 * 1024,
        nodes: INITIAL_NODES,
        groups: INITIAL_GROUPS,
        globalGroup: null,
        proxyProviders: [],
        connections: INITIAL_CONNECTIONS,
        rules: INITIAL_RULES,
        logs: INITIAL_LOGS,
      }
    : {
        trafficHistory: Array.from({ length: 60 }, (_, index) => ({
          time: `${index}s`,
          upload: 0,
          download: 0,
        })),
        currentUpload: 0,
        currentDownload: 0,
        memoryBytes: 0,
        memoryHistory: emptyMemoryHistory(),
        totalUpload: 0,
        totalDownload: 0,
        nodes: {},
        groups: [],
        globalGroup: null,
        proxyProviders: [],
        connections: [],
        rules: [],
        logs: [],
      }),
  logsPaused: false,
  lastAutoTestAt: 0,
  autoTesting: false,

  syncMihomoData: async () => {
    if (!isTauriRuntime() || !get().coreRunning) return;
    const seq = ++syncMihomoSeq;

    const attempt = async () => {
      const [proxies, rules, proxyProviders] = await Promise.all([
        getMihomoProxies(),
        getMihomoRules(),
        getMihomoProxyProviders().catch(() => null),
      ]);
      if (seq !== syncMihomoSeq || !get().coreRunning) return;
      if (proxies) {
        const nodeNames = new Set(Object.keys(proxies.nodes));
        const groupNames = new Set(proxies.groups.map((group) => group.name));
        if (proxies.globalGroup) groupNames.add(proxies.globalGroup.name);
        for (const name of nodeDelaySeqByName.keys()) {
          if (!nodeNames.has(name)) nodeDelaySeqByName.delete(name);
        }
        for (const name of groupDelaySeqByName.keys()) {
          if (!groupNames.has(name)) groupDelaySeqByName.delete(name);
        }
        for (const name of proxySelectionSeqByGroup.keys()) {
          if (!groupNames.has(name)) proxySelectionSeqByGroup.delete(name);
        }
        set({
          groups: proxies.groups,
          nodes: proxies.nodes,
          globalGroup: proxies.globalGroup ?? null,
        });
      }
      if (rules) set({ rules });
      if (proxyProviders) set({ proxyProviders });
    };

    try {
      await attempt();
    } catch {
      await new Promise((r) => window.setTimeout(r, 450));
      try {
        if (seq !== syncMihomoSeq || !get().coreRunning) return;
        await attempt();
      } catch {
        // Stay silent on transient controller startup races
      }
    }
  },
  ingestTraffic: (upload, download) => {
    set((s) => {
      const now = new Date();
      const label = formatClockTime(now, false);
      const nextHistory = [...s.trafficHistory.slice(-59), { time: label, upload, download }];
      return {
        currentUpload: upload,
        currentDownload: download,
        trafficHistory: nextHistory,
      };
    });
  },
  ingestMemory: (memoryBytes) => {
    set((s) => ({
      memoryBytes,
      memoryHistory: appendMemorySample(s.memoryHistory, memoryBytes),
    }));
  },
  ingestConnections: (snapshot) => {
    set((s) => {
      const activeIds = new Set(snapshot.active.map((c) => c.id));
      const newlyClosed: ConnectionItem[] = [];
      const previouslyClosed: ConnectionItem[] = [];

      for (const prev of s.connections) {
        if (activeIds.has(prev.id)) continue;
        if (prev.closed) {
          previouslyClosed.push(prev);
        } else {
          newlyClosed.push(markConnectionClosed(prev));
        }
      }

      const seenClosed = new Set<string>();
      const closed = [...newlyClosed, ...previouslyClosed]
        .filter((item) => {
          if (seenClosed.has(item.id)) return false;
          seenClosed.add(item.id);
          return true;
        })
        .slice(0, 200);
      return {
        totalUpload: snapshot.uploadTotal,
        totalDownload: snapshot.downloadTotal,
        connections: [...snapshot.active, ...closed],
      };
    });
  },
  appendCoreLog: (line) => {
    set((s) => {
      if (s.logsPaused) return s;
      return { logs: appendLogEntry(s.logs, "core", inferCoreLogLevel(line), line) };
    });
  },
  selectProxy: async (groupName, nodeName) => {
    if (!desktopActionAvailable(get)) return;
    const isGlobalGroup = groupName === "GLOBAL";
    const currentGlobal = isGlobalGroup ? get().globalGroup : null;
    const groupExists = currentGlobal !== null || get().groups.some((g) => g.name === groupName);
    if (isTauriRuntime() && (!get().coreRunning || !groupExists)) {
      return;
    }
    const seq = ++telemetryRequestSeq;
    proxySelectionSeqByGroup.set(groupName, seq);
    const prevNow =
      currentGlobal !== null
        ? currentGlobal.now
        : get().groups.find((g) => g.name === groupName)?.now;
    set((s) => applyProxySelection(s, groupName, nodeName));
    if (isTauriRuntime() && get().coreRunning) {
      try {
        await selectMihomoProxy(groupName, nodeName);
      } catch (err) {
        if (proxySelectionSeqByGroup.get(groupName) !== seq) return;
        if (prevNow !== undefined) {
          set((s) => applyProxySelection(s, groupName, prevNow));
        }
        showErrorToast(get().pushToast, i18n.t("store.telemetry.switchNodeFailed"), err);
        return;
      }
      if (proxySelectionSeqByGroup.get(groupName) !== seq) return;
    }
    get().pushToast({
      title: i18n.t("store.telemetry.nodeSwitched"),
      description: `${groupName} → ${nodeName}`,
      variant: "success",
    });
  },
  unfixProxyGroup: async (groupName) => {
    if (!desktopActionAvailable(get)) return;
    if (isTauriRuntime() && !get().coreRunning) return;
    try {
      await unfixMihomoProxyGroup(groupName);
      set((s) => ({
        groups: s.groups.map((g) => (g.name === groupName ? { ...g, fixed: null } : g)),
      }));
      void get().syncMihomoData();
      get().pushToast({
        title: i18n.t("store.telemetry.groupUnfixed"),
        description: groupName,
        variant: "success",
      });
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.telemetry.groupUnfixFailed"), err);
    }
  },
  updateProxyProvider: async (name) => {
    if (!desktopActionAvailable(get)) return;
    if (isTauriRuntime() && !get().coreRunning) return;
    try {
      await updateMihomoProxyProvider(name);
      void get().syncMihomoData();
      get().pushToast({
        title: i18n.t("store.telemetry.proxyProviderUpdated"),
        description: name,
        variant: "success",
      });
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.telemetry.proxyProviderUpdateFailed"), err);
    }
  },
  healthcheckProxyProvider: async (name) => {
    if (!desktopActionAvailable(get)) return;
    if (isTauriRuntime() && !get().coreRunning) return;
    try {
      await healthcheckMihomoProxyProvider(name);
      void get().syncMihomoData();
      get().pushToast({
        title: i18n.t("store.telemetry.proxyProviderChecked"),
        description: name,
        variant: "success",
      });
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.telemetry.proxyProviderCheckFailed"), err);
    }
  },
  testNodeDelay: async (nodeName) => {
    if (!desktopActionAvailable(get)) return;
    const seq = ++telemetryRequestSeq;
    nodeDelaySeqByName.set(nodeName, seq);
    set((s) => {
      const target = s.nodes[nodeName];
      if (!target) return s;
      return {
        nodes: {
          ...s.nodes,
          [nodeName]: { ...target, testing: true },
        },
      };
    });

    if (isTauriRuntime() && get().coreRunning) {
      let delay = 0;
      try {
        delay = await testMihomoNodeDelay(nodeName);
      } catch {
        delay = 0;
      }
      set((s) => {
        if (nodeDelaySeqByName.get(nodeName) !== seq) return s;
        const target = s.nodes[nodeName];
        if (!target) return s;
        return {
          nodes: {
            ...s.nodes,
            [nodeName]: { ...target, delay, testing: false },
          },
        };
      });
      return;
    }

    if (!import.meta.env.DEV) {
      set((s) => {
        const target = s.nodes[nodeName];
        if (!target) return s;
        return { nodes: { ...s.nodes, [nodeName]: { ...target, testing: false } } };
      });
      return;
    }

    const wait = 260 + Math.random() * 480;
    window.setTimeout(() => {
      set((s) => {
        if (nodeDelaySeqByName.get(nodeName) !== seq) return s;
        const target = s.nodes[nodeName];
        if (!target) return s;
        const nextDelay = Math.random() < 0.08 ? 0 : Math.round(28 + Math.random() * 240);
        return {
          nodes: {
            ...s.nodes,
            [nodeName]: { ...target, delay: nextDelay, testing: false },
          },
        };
      });
    }, wait);
  },
  testGroupDelay: async (groupName, options) => {
    if (!desktopActionAvailable(get)) return;
    const silent = options?.silent === true;
    const group = get().groups.find((g) => g.name === groupName);
    if (!group) return;

    if (isTauriRuntime() && get().coreRunning) {
      const groupSeq = ++telemetryRequestSeq;
      groupDelaySeqByName.set(groupName, groupSeq);
      const ownedNodeSeqs = new Map<string, number>();
      for (const name of group.all) {
        const seq = ++telemetryRequestSeq;
        nodeDelaySeqByName.set(name, seq);
        ownedNodeSeqs.set(name, seq);
      }
      set((s) => {
        const nextNodes = { ...s.nodes };
        for (const name of group.all) {
          if (nextNodes[name]) {
            nextNodes[name] = { ...nextNodes[name], testing: true };
          }
        }
        return { nodes: nextNodes };
      });
      if (!silent) {
        get().pushToast({
          title: i18n.t("store.telemetry.testingGroup", { group: groupName }),
          description: i18n.t("store.telemetry.nodeCount", { count: group.all.length }),
        });
      }

      try {
        const result = await testMihomoGroupDelay(groupName);
        set((s) => {
          const nextNodes = { ...s.nodes };
          for (const name of group.all) {
            if (nextNodes[name] && nodeDelaySeqByName.get(name) === ownedNodeSeqs.get(name)) {
              const delayMs = result[name];
              nextNodes[name] = {
                ...nextNodes[name],
                delay: typeof delayMs === "number" && delayMs > 0 ? delayMs : 0,
                testing: false,
              };
            }
          }
          return { nodes: nextNodes };
        });
      } catch {
        if (groupDelaySeqByName.get(groupName) !== groupSeq) return;
        await Promise.all(group.all.map((name) => get().testNodeDelay(name)));
      }
      return;
    }

    if (!import.meta.env.DEV) return;

    group.all.forEach((name) => void get().testNodeDelay(name));
    if (!silent) {
      get().pushToast({
        title: i18n.t("store.telemetry.testingGroup", { group: groupName }),
        description: i18n.t("store.telemetry.nodeCount", { count: group.all.length }),
      });
    }
  },
  runAutoDelayTest: async (reason = "interval") => {
    const state = get();
    if (!state.coreRunning || state.autoTesting) return;
    // Avoid re-running startup/enter probes within the throttle window.
    if (reason !== "interval" && Date.now() - state.lastAutoTestAt < AUTO_TEST_TRIGGER_GAP_MS) {
      return;
    }

    if (state.groups.length === 0) {
      await get().syncMihomoData();
      if (!get().coreRunning || get().groups.length === 0) return;
    }

    const targets = get().groups.filter((g) => AUTO_TEST_GROUP_TYPES.has(g.type));
    if (targets.length === 0) return;

    set({ autoTesting: true, lastAutoTestAt: Date.now() });
    try {
      for (const group of targets) {
        if (!get().coreRunning) break;
        await get().testGroupDelay(group.name, { silent: true });
        if (get().autoSelectFastest) {
          const fresh = get();
          const currentGroup = fresh.groups.find((g) => g.name === group.name);
          if (currentGroup && !currentGroup.fixed) {
            const groupNames = new Set(fresh.groups.map((g) => g.name));
            let bestName: string | null = null;
            let bestDelay = Number.POSITIVE_INFINITY;
            for (const name of currentGroup.all) {
              // Only compare direct leaf nodes; skip subgroup references so composite
              // top-level selectors (whose members are subgroups) are never auto-switched.
              if (groupNames.has(name)) continue;
              const delay = fresh.nodes[name]?.delay;
              if (typeof delay === "number" && delay > 0 && delay < bestDelay) {
                bestDelay = delay;
                bestName = name;
              }
            }
            if (bestName && bestName !== currentGroup.now) {
              const chosen = bestName;
              let switched = true;
              if (isTauriRuntime() && fresh.coreRunning) {
                try {
                  await selectMihomoProxy(currentGroup.name, chosen);
                } catch {
                  // Best-effort auto-selection; keep the current node on failure.
                  switched = false;
                }
              }
              if (switched) {
                set((s) => ({
                  groups: s.groups.map((g) =>
                    g.name === currentGroup.name ? { ...g, now: chosen } : g
                  ),
                }));
              }
            }
          }
        }
      }
    } finally {
      set({ autoTesting: false });
    }
  },
  closeConnection: async (id) => {
    if (!desktopActionAvailable(get)) return;
    const previous = get().connections.find((c) => c.id === id);
    set((s) => ({
      connections: s.connections.map((c) => (c.id === id ? markConnectionClosed(c) : c)),
    }));
    if (isTauriRuntime() && get().coreRunning) {
      try {
        await closeMihomoConnection(id);
      } catch (err) {
        set((s) => ({
          connections: s.connections.map((c) => {
            if (c.id !== id || !c.closed) return c;
            return previous ? restoreConnectionFields(c, previous) : { ...c, closed: false };
          }),
        }));
        showErrorToast(get().pushToast, i18n.t("store.telemetry.closeConnectionFailed"), err);
      }
    }
  },
  closeAllConnections: async () => {
    if (!desktopActionAvailable(get)) return;
    const previous = new Map(get().connections.map((c) => [c.id, c]));
    set((s) => ({
      connections: s.connections.map(markConnectionClosed),
    }));
    if (isTauriRuntime() && get().coreRunning) {
      try {
        await closeAllMihomoConnections();
      } catch (err) {
        set((s) => ({
          connections: s.connections.map((c) => {
            const original = previous.get(c.id);
            if (!original || original.closed || !c.closed) return c;
            return restoreConnectionFields(c, original);
          }),
        }));
        showErrorToast(get().pushToast, i18n.t("store.telemetry.closeAllConnectionsFailed"), err);
        return;
      }
    }
    get().pushToast({ title: i18n.t("store.telemetry.allConnectionsClosed") });
  },
  toggleLogsPaused: () => set((s) => ({ logsPaused: !s.logsPaused })),
  clearLogs: async () => {
    if (!desktopActionAvailable(get)) return false;
    try {
      await ipcClearLogs();
      set({ logs: [] });
      return true;
    } catch (err) {
      showErrorToast(get().pushToast, i18n.t("store.telemetry.clearLogsFailed"), err);
      return false;
    }
  },
  tickTelemetry: () => {
    if (!import.meta.env.DEV) return;
    set((s) => {
      if (!s.coreRunning) return s;
      const now = new Date();
      const label = formatClockTime(now, false);
      const upload = Math.round(32_000 + Math.random() * 145_000);
      const download = Math.round(280_000 + Math.random() * 2_450_000);
      const nextHistory = [...s.trafficHistory.slice(-59), { time: label, upload, download }];

      let nextLogs = s.logs;
      if (!s.logsPaused && Math.random() < 0.35) {
        const samples: Array<{ level: LogEntry["level"]; payload: string }> = [
          {
            level: "info",
            payload:
              "[TCP] 127.0.0.1:54912 --> api.github.com:443 match DomainSuffix(github.com) using 🇭🇰 香港 01 · IPLC",
          },
          {
            level: "debug",
            payload:
              "[UDP] 198.18.0.1:60122 --> dns.google:443 match Geosite(google) using 🇺🇸 美国 01 · 硅谷",
          },
          {
            level: "info",
            payload: "[DNS] cache hit www.youtube.com -> 142.250.72.206",
          },
        ];
        const pick = samples[Math.floor(Math.random() * samples.length)];
        const entry: LogEntry = {
          id: `log-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
          timestamp: formatClockTime(now),
          level: pick.level,
          payload: pick.payload,
        };
        nextLogs = [entry, ...s.logs].slice(0, 500);
      }

      const memoryBytes = Math.round(36 * 1024 * 1024 + Math.random() * 5 * 1024 * 1024);

      return {
        currentUpload: upload,
        currentDownload: download,
        totalUpload: s.totalUpload + upload,
        totalDownload: s.totalDownload + download,
        memoryBytes,
        memoryHistory: appendMemorySample(s.memoryHistory, memoryBytes),
        trafficHistory: nextHistory,
        logs: nextLogs,
      };
    });
  },
});
