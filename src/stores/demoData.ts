import type {
  ConnectionItem,
  LogEntry,
  ProfileMeta,
  ProxyGroup,
  ProxyNode,
  RuleItem,
  TrafficPoint,
} from "@/types/vanta";
import { formatClockTime } from "@/lib/format";
import { MEMORY_HISTORY_LENGTH } from "./memoryHistory";

/** Browser-preview fixtures; Tauri builds start with empty runtime data. */
export const INITIAL_NODES: Record<string, ProxyNode> = {
  "🇭🇰 香港 01 · IPLC": { name: "🇭🇰 香港 01 · IPLC", type: "VLESS", udp: true, delay: 42 },
  "🇭🇰 香港 02 · BGP": { name: "🇭🇰 香港 02 · BGP", type: "Trojan", udp: true, delay: 58 },
  "🇭🇰 香港 03 · 专线": { name: "🇭🇰 香港 03 · 专线", type: "Hysteria2", udp: true, delay: 67 },
  "🇸🇬 新加坡 01 · 低延迟": { name: "🇸🇬 新加坡 01 · 低延迟", type: "VLESS", udp: true, delay: 86 },
  "🇸🇬 新加坡 02 · 流媒体": {
    name: "🇸🇬 新加坡 02 · 流媒体",
    type: "Shadowsocks",
    udp: true,
    delay: 112,
  },
  "🇯🇵 日本 01 · 东京": { name: "🇯🇵 日本 01 · 东京", type: "Trojan", udp: true, delay: 74 },
  "🇯🇵 日本 02 · 大阪": { name: "🇯🇵 日本 02 · 大阪", type: "VMess", udp: true, delay: 168 },
  "🇺🇸 美国 01 · 硅谷": { name: "🇺🇸 美国 01 · 硅谷", type: "VLESS", udp: true, delay: 184 },
  "🇺🇸 美国 02 · 洛杉矶": { name: "🇺🇸 美国 02 · 洛杉矶", type: "Hysteria2", udp: true, delay: 235 },
  "🇬🇧 英国 01 · 伦敦": { name: "🇬🇧 英国 01 · 伦敦", type: "TUIC", udp: true, delay: 298 },
  "🇩🇪 德国 01 · 法兰克福": {
    name: "🇩🇪 德国 01 · 法兰克福",
    type: "Shadowsocks",
    udp: false,
    delay: 428,
  },
  "🇹🇼 台湾 01 · 台北": { name: "🇹🇼 台湾 01 · 台北", type: "Trojan", udp: true, delay: 0 },
  "⚡ 自动选择": { name: "⚡ 自动选择", type: "URLTest", udp: true, delay: 42 },
  DIRECT: { name: "DIRECT", type: "Direct", udp: true, delay: 12 },
  REJECT: { name: "REJECT", type: "Reject", udp: false, delay: null },
};

export const INITIAL_GROUPS: ProxyGroup[] = [
  {
    name: "🚀 节点选择",
    type: "Selector",
    now: "🇭🇰 香港 01 · IPLC",
    all: [
      "⚡ 自动选择",
      "🇭🇰 香港 01 · IPLC",
      "🇭🇰 香港 02 · BGP",
      "🇸🇬 新加坡 01 · 低延迟",
      "🇯🇵 日本 01 · 东京",
      "🇺🇸 美国 01 · 硅谷",
      "🇬🇧 英国 01 · 伦敦",
      "🇩🇪 德国 01 · 法兰克福",
      "🇹🇼 台湾 01 · 台北",
    ],
  },
  {
    name: "⚡ 自动选择",
    type: "URLTest",
    now: "🇭🇰 香港 01 · IPLC",
    all: [
      "🇭🇰 香港 01 · IPLC",
      "🇭🇰 香港 02 · BGP",
      "🇭🇰 香港 03 · 专线",
      "🇸🇬 新加坡 01 · 低延迟",
      "🇯🇵 日本 01 · 东京",
    ],
  },
  {
    name: "🤖 AI 服务",
    type: "Selector",
    now: "🇺🇸 美国 01 · 硅谷",
    all: [
      "🇺🇸 美国 01 · 硅谷",
      "🇺🇸 美国 02 · 洛杉矶",
      "🇸🇬 新加坡 01 · 低延迟",
      "🇯🇵 日本 01 · 东京",
      "🇬🇧 英国 01 · 伦敦",
    ],
  },
  {
    name: "📺 流媒体",
    type: "Selector",
    now: "🇸🇬 新加坡 02 · 流媒体",
    all: [
      "🇸🇬 新加坡 02 · 流媒体",
      "🇭🇰 香港 03 · 专线",
      "🇯🇵 日本 02 · 大阪",
      "🇺🇸 美国 02 · 洛杉矶",
      "DIRECT",
    ],
  },
];

export const INITIAL_PROFILES: ProfileMeta[] = [
  {
    id: "prof-1",
    name: "主力订阅 · IPLC 专线",
    url: "https://sub.example.com/api/v1/client/subscribe?token=demo_primary",
    type: "remote",
    updatedAt: Date.now() - 1000 * 60 * 18,
    usedBytes: 84.6 * 1024 * 1024 * 1024,
    totalBytes: 300 * 1024 * 1024 * 1024,
    expireAt: Date.now() + 1000 * 60 * 60 * 24 * 46,
    nodeCount: 48,
    ruleCount: 1284,
    yamlPreview: `mixed-port: 7897\nallow-lan: false\nmode: rule\nlog-level: info\n\nproxies:\n  - name: "🇭🇰 香港 01 · IPLC"\n    type: vless\n    server: hk01.example.net\n    port: 443\n    udp: true\n`,
  },
  {
    id: "prof-2",
    name: "备用机场 · 东京/美西",
    url: "https://backup.example.org/vanta/sub?key=demo_backup",
    type: "remote",
    updatedAt: Date.now() - 1000 * 60 * 60 * 5,
    usedBytes: 18.2 * 1024 * 1024 * 1024,
    totalBytes: 150 * 1024 * 1024 * 1024,
    expireAt: Date.now() + 1000 * 60 * 60 * 24 * 120,
    nodeCount: 24,
    ruleCount: 842,
    yamlPreview: `mixed-port: 7897\nmode: rule\nproxies:\n  - name: "🇯🇵 日本 01 · 东京"\n    type: trojan\n    server: jp01.example.org\n    port: 443\n`,
  },
  {
    id: "prof-3",
    name: "公司内网分流 · 本地配置",
    type: "local",
    updatedAt: Date.now() - 1000 * 60 * 60 * 24 * 3,
    usedBytes: 0,
    totalBytes: 0,
    nodeCount: 6,
    ruleCount: 96,
    yamlPreview: `mixed-port: 7897\nmode: rule\nrules:\n  - DOMAIN-SUFFIX,corp.internal,DIRECT\n  - MATCH,🚀 节点选择\n`,
  },
];

export const INITIAL_CONNECTIONS: ConnectionItem[] = [
  {
    id: "conn-1",
    process: "Google Chrome",
    host: "api.github.com:443",
    network: "tcp",
    type: "HTTPS",
    sourceIP: "127.0.0.1:54120",
    destinationIP: "140.82.114.6",
    rule: "DOMAIN-SUFFIX",
    rulePayload: "github.com",
    chains: ["🇭🇰 香港 01 · IPLC", "🚀 节点选择"],
    upload: 184_320,
    download: 2_450_120,
    uploadSpeed: 12_400,
    downloadSpeed: 318_000,
    startTime: Date.now() - 1000 * 42,
  },
  {
    id: "conn-2",
    process: "Google Chrome",
    host: "generativelanguage.googleapis.com:443",
    network: "tcp",
    type: "HTTPS",
    sourceIP: "127.0.0.1:54138",
    destinationIP: "142.250.190.42",
    rule: "DOMAIN-SUFFIX",
    rulePayload: "googleapis.com",
    chains: ["🇺🇸 美国 01 · 硅谷", "🤖 AI 服务"],
    upload: 512_000,
    download: 8_910_000,
    uploadSpeed: 48_200,
    downloadSpeed: 942_000,
    startTime: Date.now() - 1000 * 115,
  },
  {
    id: "conn-3",
    process: "Google Chrome",
    host: "www.youtube.com:443",
    network: "udp",
    type: "TUN",
    sourceIP: "198.18.0.1:61204",
    destinationIP: "142.250.72.206",
    rule: "GEOSITE",
    rulePayload: "youtube",
    chains: ["🇸🇬 新加坡 02 · 流媒体", "📺 流媒体"],
    upload: 920_000,
    download: 42_600_000,
    uploadSpeed: 84_000,
    downloadSpeed: 3_420_000,
    startTime: Date.now() - 1000 * 320,
  },
  {
    id: "conn-4",
    process: "Terminal",
    host: "registry.npmjs.org:443",
    network: "tcp",
    type: "HTTPS",
    sourceIP: "127.0.0.1:54210",
    destinationIP: "104.16.25.34",
    rule: "MATCH",
    rulePayload: "",
    chains: ["🇭🇰 香港 01 · IPLC", "🚀 节点选择"],
    upload: 42_100,
    download: 1_280_000,
    uploadSpeed: 4_100,
    downloadSpeed: 126_000,
    startTime: Date.now() - 1000 * 18,
  },
  {
    id: "conn-5",
    process: "Finder",
    host: "apple.com:443",
    network: "tcp",
    type: "HTTPS",
    sourceIP: "127.0.0.1:54012",
    destinationIP: "17.253.144.10",
    rule: "GEOSITE",
    rulePayload: "apple-cn",
    chains: ["DIRECT"],
    upload: 18_400,
    download: 312_000,
    uploadSpeed: 0,
    downloadSpeed: 0,
    startTime: Date.now() - 1000 * 540,
    closed: true,
  },
];

export const INITIAL_RULES: RuleItem[] = [
  { id: 1, type: "DOMAIN-SUFFIX", payload: "openai.com", proxy: "🤖 AI 服务" },
  { id: 2, type: "DOMAIN-SUFFIX", payload: "anthropic.com", proxy: "🤖 AI 服务" },
  { id: 3, type: "DOMAIN-SUFFIX", payload: "googleapis.com", proxy: "🤖 AI 服务" },
  { id: 4, type: "GEOSITE", payload: "youtube", proxy: "📺 流媒体" },
  { id: 5, type: "GEOSITE", payload: "netflix", proxy: "📺 流媒体" },
  { id: 6, type: "DOMAIN-SUFFIX", payload: "github.com", proxy: "🚀 节点选择" },
  { id: 7, type: "DOMAIN-SUFFIX", payload: "githubusercontent.com", proxy: "🚀 节点选择" },
  { id: 8, type: "GEOSITE", payload: "category-ads-all", proxy: "REJECT" },
  { id: 9, type: "GEOSITE", payload: "apple-cn", proxy: "DIRECT" },
  { id: 10, type: "GEOSITE", payload: "cn", proxy: "DIRECT" },
  { id: 11, type: "GEOIP", payload: "CN", proxy: "DIRECT" },
  { id: 12, type: "IP-CIDR", payload: "192.168.0.0/16", proxy: "DIRECT" },
  { id: 13, type: "IP-CIDR", payload: "127.0.0.0/8", proxy: "DIRECT" },
  { id: 14, type: "MATCH", payload: "All Remaining Traffic", proxy: "🚀 节点选择" },
];

export const INITIAL_LOGS: LogEntry[] = [
  {
    id: "l-1",
    timestamp: "20:38:01",
    level: "info",
    payload: "Start initial configuration in progress",
  },
  {
    id: "l-2",
    timestamp: "20:38:01",
    level: "info",
    payload: "Geodata Loader mode: memconservative",
  },
  {
    id: "l-3",
    timestamp: "20:38:02",
    level: "info",
    payload: "RESTful API listening at: 127.0.0.1:9097",
  },
  {
    id: "l-4",
    timestamp: "20:38:02",
    level: "info",
    payload: "Mixed(http+socks) proxy listening at: 127.0.0.1:7897",
  },
  {
    id: "l-5",
    timestamp: "20:38:05",
    level: "debug",
    payload:
      "[TCP] 127.0.0.1:54120 --> api.github.com:443 match DomainSuffix(github.com) using 🚀 节点选择[🇭🇰 香港 01 · IPLC]",
  },
  {
    id: "l-6",
    timestamp: "20:38:09",
    level: "warning",
    payload: "[URLTest] 🇹🇼 台湾 01 · 台北 delay test timeout after 5000ms",
  },
  {
    id: "l-7",
    timestamp: "20:38:14",
    level: "info",
    payload: "[DNS] resolve generativelanguage.googleapis.com -> 142.250.190.42 (18ms)",
  },
];

export function createInitialMemory(): number[] {
  return Array.from({ length: MEMORY_HISTORY_LENGTH }, (_, index) =>
    Math.round(
      36 * 1024 * 1024 + Math.sin(index * 0.3) * 3 * 1024 * 1024 + Math.random() * 2 * 1024 * 1024
    )
  );
}

export function createInitialTraffic(): TrafficPoint[] {
  const now = Date.now();
  return Array.from({ length: 60 }, (_, index) => {
    const pointTime = new Date(now - (59 - index) * 1000);
    const label = formatClockTime(pointTime, false);
    return {
      time: label,
      upload: Math.round(45_000 + Math.sin(index * 0.4) * 28_000 + Math.random() * 40_000),
      download: Math.round(620_000 + Math.cos(index * 0.35) * 380_000 + Math.random() * 520_000),
    };
  });
}
