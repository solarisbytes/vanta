import { canonicalizeOverrides } from "@/lib/policyDraft";
import { localDateKey, parseLocalDateKey } from "@/lib/date";
import { renderRuleLine } from "@/lib/ruleRuntime";
import type {
  AppUpdateStatus,
  CoreUpdateStatus,
  GeodataStatus,
  LeakCheckReport,
  NetworkSensorStatus,
  OverrideFileV2,
  PlannedRule,
  Policy,
  PolicyWorkspace,
  ProfileMeta,
  Rule,
  RuleItem,
  TrafficDay,
  TrafficDimensionRow,
  TrafficQuarter,
  TrafficQuarters,
  TrafficStats,
} from "@/types/vanta";

function demoGeodataStatus(): GeodataStatus {
  const updatedAt = Date.now() - 3 * 60 * 60 * 1000;
  return {
    autoUpdate: true,
    updateIntervalHours: 24,
    source: "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest",
    files: [
      {
        name: "geoip.metadb",
        label: "GeoIP",
        present: true,
        optional: false,
        sizeBytes: 8_518_834,
        updatedAt,
      },
      {
        name: "geosite.dat",
        label: "GeoSite",
        present: true,
        optional: false,
        sizeBytes: 4_375_652,
        updatedAt,
      },
      {
        name: "ASN.mmdb",
        label: "ASN",
        present: true,
        optional: true,
        sizeBytes: 9_112_934,
        updatedAt,
      },
    ],
  };
}

function demoLeakCheckReport(): LeakCheckReport {
  return {
    checkedAt: Date.now(),
    tunEnabled: true,
    items: [
      { id: "tunMode", status: "pass", detail: null },
      { id: "systemDns", status: "pass", detail: "198.18.0.28" },
      {
        id: "upstreamDns",
        status: "pass",
        detail: "92.60.43.4 · JP · AS3258 xTom Japan Corporation",
      },
      {
        id: "ipv4Exit",
        status: "pass",
        detail: "194.50.154.129 · JP Tokyo · AS3258 xTom Japan Corporation",
      },
      { id: "ipv6Leak", status: "pass", detail: null },
    ],
  };
}

function demoNetworkSensorStatus(): NetworkSensorStatus {
  return {
    mixedPort: 7899,
    systemProxy: {
      available: true,
      enabled: true,
      host: "127.0.0.1",
      port: 7899,
      matchesVanta: true,
    },
    tun: {
      configured: false,
      coreRunning: false,
      runtimeEnabled: false,
      interfaceFound: false,
      interfaceName: null,
      interfaceAddress: null,
      supported: true,
    },
    terminal: {
      shell: "zsh",
      rcPath: "/Users/demo/.zshrc",
      rcExists: true,
      hasProxyExports: false,
      managedBlock: false,
    },
    tools: [
      {
        id: "git",
        state: "synced",
        supported: true,
        managed: true,
        configPath: "/Users/demo/.gitconfig",
        httpProxy: "http://127.0.0.1:7899",
        httpsProxy: "http://127.0.0.1:7899",
        detail: null,
      },
      {
        id: "npm",
        state: "off",
        supported: true,
        managed: false,
        configPath: "/Users/demo/.npmrc",
        httpProxy: null,
        httpsProxy: null,
        detail: null,
      },
      {
        id: "docker",
        state: "external",
        supported: true,
        managed: false,
        configPath: "/Users/demo/.docker/config.json",
        httpProxy: "http://127.0.0.1:8080",
        httpsProxy: "http://127.0.0.1:8080",
        detail: null,
      },
      {
        id: "homebrew",
        state: "off",
        supported: true,
        managed: false,
        configPath: "/Users/demo/.zshrc",
        httpProxy: null,
        httpsProxy: null,
        detail: null,
      },
    ],
    ownershipError: null,
    capturedAt: Date.now(),
  };
}

function demoCoreUpdateStatus(): CoreUpdateStatus {
  return {
    currentVersion: "v1.19.2",
    latestVersion: "v1.19.35",
    updateAvailable: true,
    autoUpdate: true,
    updateIntervalHours: 24,
    lastCheckedAt: Date.now() - 2 * 60 * 60 * 1000,
    managed: false,
    source: "https://api.github.com/repos/MetaCubeX/mihomo/releases/latest",
  };
}

let demoAppUpdateInstalled = false;

function demoAppUpdateStatus(): AppUpdateStatus {
  return {
    currentVersion: "0.4.0",
    latestVersion: "0.4.1",
    updateAvailable: !demoAppUpdateInstalled,
    autoCheck: true,
    updateIntervalHours: 24,
    lastCheckedAt: Date.now() - 5 * 60 * 1000,
    releaseNotes:
      "- Added in-app software updates\n- Improved connection stability\n- Refined settings layout",
    releaseDate: Math.floor(Date.now() / 1000) - 24 * 60 * 60,
    restartRequired: demoAppUpdateInstalled,
    source: "https://github.com/solarisbytes/vanta/releases/latest/download/latest.json",
  };
}

export interface DemoRuleWorkspaceContext {
  rules: readonly RuleItem[];
  profiles: readonly ProfileMeta[];
  activeProfileId: string;
}

function runtimeRuleLine(rule: RuleItem): string {
  const type = rule.type.toUpperCase().replace(/[^A-Z0-9]/g, "");
  if (type === "MATCH" || type === "FINAL") return `MATCH,${rule.proxy}`;
  return `${rule.type},${rule.payload},${rule.proxy}`;
}

function demoRuleTargetName(target: Rule["target"], policies: readonly Policy[]): string {
  switch (target.kind) {
    case "builtin":
      return target.name;
    case "mainGroup":
    case "profileDefault":
      return "PROXY";
    case "profileGroup":
      return target.group;
    case "policy":
      return policies.find((policy) => policy.id === target.id)?.name ?? target.id;
  }
}

let demoOverridesV2: OverrideFileV2 = { version: 2, policies: [], rules: [] };

let demoRevision = 0;

function demoPolicyWorkspace(context?: DemoRuleWorkspaceContext): PolicyWorkspace {
  const profile =
    context?.profiles.find((item) => item.id === context.activeProfileId) ?? context?.profiles[0];
  const profileRules: PlannedRule[] = (context?.rules ?? []).map((rule, index) => ({
    id: `profile:${index}`,
    line: runtimeRuleLine(rule),
    source: "profile",
  }));
  return {
    topology: {
      mainGroup: "PROXY",
      sources: [],
      syntheticGroups: [{ name: "PROXY", kind: "primary" }],
      groupNames: ["PROXY"],
      validTargets: ["COMPATIBLE", "DIRECT", "GLOBAL", "PASS", "PROXY", "REJECT", "REJECT-DROP"],
      staticNodes: ["HK 01", "HK 02", "JP 01", "SG 01", "US 01"],
      hasProxyProviders: false,
      proxyProviderKeys: [],
      groupMembers: { PROXY: ["HK 01", "JP 01", "SG 01", "US 01", "DIRECT"] },
      profileRulesByTarget: {
        PROXY: [{ condition: "MATCH", modifiers: [] }],
      },
    },
    diagnostics: [],
    claimedGroups: {},
    summaries: demoOverridesV2.policies.map((policy) => ({
      id: policy.id,
      name: policy.name,
      enabled: policy.enabled,
      matchedStaticNodes: [],
      matchedStaticCount: 0,
      ruleCount: demoOverridesV2.rules.filter(
        (rule) => rule.enabled && rule.target.kind === "policy" && rule.target.id === policy.id
      ).length,
      matchedRuleCount: policy.matchedRules?.length ?? 0,
      inheritedRuleCount: 0,
      mergedGroupTargets: [],
      placementParents: [],
      referencedByPolicies: [],
      shadowedBindings: [],
      fullyShadowed: false,
      unused: false,
    })),
    migrationReport: null,
    ruleWorkspace: {
      profileId: profile?.id ?? null,
      profileName: profile?.name ?? null,
      profileUpdatedAt: profile?.updatedAt ?? 0,
      profileRules,
      expectedRules: [
        ...demoOverridesV2.rules
          .filter((rule) => rule.enabled && rule.condition.trim().length > 0)
          .map((rule) => ({
            id: `custom:${rule.id}`,
            line: renderRuleLine(
              rule.condition,
              demoRuleTargetName(rule.target, demoOverridesV2.policies),
              rule.modifiers ?? []
            ),
            source: "custom" as const,
          })),
        ...profileRules,
      ],
    },
  };
}

let demoTrafficCleared = false;

const DEMO_HOUR_WEIGHTS = [
  0.03, 0.02, 0.01, 0.01, 0.02, 0.08, 0.32, 0.75, 1.05, 1.2, 1.3, 1.45, 1.2, 0.95, 0.85, 0.9, 1.05,
  1.25, 1.45, 1.65, 1.8, 1.55, 1.05, 0.48,
];

const DEMO_QUARTER_SHAPE = [0.78, 0.94, 1.16, 1.12];

function demoTrafficStats(days: number): TrafficStats {
  const count = Math.max(1, Math.min(365, Math.floor(days)));
  const now = new Date();
  if (demoTrafficCleared) {
    return {
      days: Array.from({ length: count }, (_, index) => {
        const offset = count - 1 - index;
        return {
          day: localDateKey(new Date(now.getFullYear(), now.getMonth(), now.getDate() - offset)),
          upload: 0,
          download: 0,
        };
      }),
      host: [],
      egress: [],
      totalUpload: 0,
      totalDownload: 0,
    };
  }
  const dates: TrafficDay[] = [];
  for (let offset = count - 1; offset >= 0; offset -= 1) {
    const date = new Date(now.getFullYear(), now.getMonth(), now.getDate() - offset);
    const factor = 0.72 + ((offset * 37) % 13) / 24;
    dates.push({
      day: localDateKey(date),
      upload: Math.round(26_000_000 * factor),
      download: Math.round(382_000_000 * factor),
    });
  }
  const totalUpload = dates.reduce((sum, day) => sum + day.upload, 0);
  const totalDownload = dates.reduce((sum, day) => sum + day.download, 0);

  const dimensionRows = (seeds: Array<[string, number]>): TrafficDimensionRow[] =>
    seeds.map(([key, share]) => ({
      key,
      upload: Math.round(totalUpload * share),
      download: Math.round(totalDownload * share),
    }));

  return {
    days: dates,
    totalUpload,
    totalDownload,
    host: dimensionRows([
      ["cdn.example.com", 0.34],
      ["updates.example.net", 0.21],
      ["media.example.org", 0.16],
      ["api.example.com", 0.1],
      ["Other", 0.07],
    ]),
    egress: dimensionRows([
      ["Node A · Tokyo", 0.41],
      ["Node B · Singapore", 0.27],
      ["DIRECT", 0.13],
      ["Node C · Los Angeles", 0.09],
    ]),
    rule: dimensionRows([
      ["DOMAIN-SUFFIX,example.com", 0.44],
      ["DOMAIN-SUFFIX,example.net", 0.21],
      ["MATCH", 0.25],
    ]),
    process: dimensionRows([
      ["Google Chrome", 0.52],
      ["Terminal", 0.19],
      ["curl", 0.09],
    ]),
  };
}

function demoTrafficQuarters(day?: string): TrafficQuarters {
  const now = new Date();
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const targetKey = day ?? localDateKey(today);
  const target = parseLocalDateKey(targetKey);
  const emptyQuarters = (): TrafficQuarter[] =>
    Array.from({ length: 96 }, (_, index) => ({
      startMinute: index * 15,
      upload: 0,
      download: 0,
    }));
  if (!target) {
    return { day: targetKey, quarters: emptyQuarters(), totalUpload: 0, totalDownload: 0 };
  }
  if (demoTrafficCleared || target > today) {
    return { day: targetKey, quarters: emptyQuarters(), totalUpload: 0, totalDownload: 0 };
  }

  const offset = Math.round((today.getTime() - target.getTime()) / 86_400_000);
  const factor = 0.72 + ((offset * 37) % 13) / 24;
  const dayUpload = Math.round(26_000_000 * factor);
  const dayDownload = Math.round(382_000_000 * factor);
  const lastActiveMinute = offset === 0 ? now.getHours() * 60 + now.getMinutes() : 23 * 60 + 45;
  const weights = Array.from({ length: 96 }, (_, index) => {
    if (index * 15 > lastActiveMinute) return 0;
    return DEMO_HOUR_WEIGHTS[Math.floor(index / 4)] * DEMO_QUARTER_SHAPE[index % 4];
  });
  const weightSum = weights.reduce((sum, weight) => sum + weight, 0);
  const quarters = emptyQuarters().map((item, index) => {
    if (weights[index] === 0 || weightSum === 0) return item;
    return {
      ...item,
      upload: Math.round((dayUpload * weights[index]) / weightSum),
      download: Math.round((dayDownload * weights[index]) / weightSum),
    };
  });
  return {
    day: targetKey,
    quarters,
    totalUpload: quarters.reduce((sum, item) => sum + item.upload, 0),
    totalDownload: quarters.reduce((sum, item) => sum + item.download, 0),
  };
}

export const tauriDemo = {
  geodataStatus: demoGeodataStatus,
  leakCheckReport: demoLeakCheckReport,
  networkSensorStatus: demoNetworkSensorStatus,
  coreUpdateStatus: demoCoreUpdateStatus,
  appUpdateStatus: demoAppUpdateStatus,
  policyWorkspace: demoPolicyWorkspace,
  overrides: () => canonicalizeOverrides(demoOverridesV2),
  applyOverrides(draft: OverrideFileV2): number {
    demoOverridesV2 = draft;
    demoRevision += 1;
    return demoRevision;
  },
  setAppUpdateInstalled(installed: boolean) {
    demoAppUpdateInstalled = installed;
  },
  trafficStats: demoTrafficStats,
  trafficQuarters: demoTrafficQuarters,
  clearTrafficStats() {
    demoTrafficCleared = true;
  },
};
