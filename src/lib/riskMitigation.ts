import type { DiagnosticEgressIpStage, NodeHealthNode } from "@/types/vanta";
import {
  MIN_RANKED_SAMPLES,
  rankNodesForLeaderboard,
  type RankedNodeHealth,
} from "@/lib/nodeStability";

export type RiskSeverity = "high" | "medium" | "low" | "unknown";

export type NodeRiskReasonCode =
  | "insufficient-samples"
  | "consecutive-failures"
  | "low-success-rate"
  | "high-p95"
  | "high-jitter"
  | "healthy";

export interface NodeRiskReason {
  code: NodeRiskReasonCode;
  severity: RiskSeverity;
  params?: Record<string, number>;
}

export interface NodeRiskAssessment {
  severity: RiskSeverity;
  reasons: NodeRiskReason[];
  suggestSwitch: boolean;
}

export type ExitRiskReasonCode =
  | "exit-unavailable"
  | "asn-unavailable"
  | "asn-not-found"
  | "datacenter-asn"
  | "residential-or-other";

export interface ExitRiskReason {
  code: ExitRiskReasonCode;
  severity: RiskSeverity;
  params?: { provider?: string; asn?: number };
}

export interface ExitRiskAssessment {
  severity: RiskSeverity;
  reasons: ExitRiskReason[];
  isDatacenter: boolean;
}

const SEVERITY_RANK: Record<RiskSeverity, number> = {
  unknown: 0,
  low: 1,
  medium: 2,
  high: 3,
};

const LOW_SUCCESS_RATE_THRESHOLD = 0.7;
const MEDIUM_SUCCESS_RATE_THRESHOLD = 0.9;
const HIGH_P95_THRESHOLD_MS = 1000;
const HIGH_JITTER_THRESHOLD_MS = 150;
const DEFAULT_SWITCH_CANDIDATE_LIMIT = 3;

const RESIDENTIAL_KEYWORDS = [
  "fiber",
  "cable",
  "broadband",
  "telecom",
  "wireless",
  "mobile",
  "residential",
  "dsl",
];

const DATACENTER_PROVIDERS: ReadonlyArray<{ keywords: readonly string[]; label: string }> = [
  { keywords: ["amazon", "aws"], label: "AWS" },
  { keywords: ["google", "google cloud"], label: "Google Cloud" },
  { keywords: ["microsoft", "azure"], label: "Microsoft Azure" },
  { keywords: ["oracle"], label: "Oracle Cloud" },
  { keywords: ["alibaba", "aliyun"], label: "Alibaba Cloud" },
  { keywords: ["tencent"], label: "Tencent Cloud" },
  { keywords: ["digitalocean"], label: "DigitalOcean" },
  { keywords: ["ovh"], label: "OVH" },
  { keywords: ["hetzner"], label: "Hetzner" },
  { keywords: ["linode", "akamai"], label: "Linode" },
  { keywords: ["vultr"], label: "Vultr" },
  { keywords: ["contabo"], label: "Contabo" },
  { keywords: ["cloudflare"], label: "Cloudflare" },
  { keywords: ["m247"], label: "M247" },
  { keywords: ["leaseweb"], label: "Leaseweb" },
  { keywords: ["choopa"], label: "Choopa" },
  { keywords: ["datacamp"], label: "Datacamp" },
  { keywords: ["scaleway"], label: "Scaleway" },
  { keywords: ["upcloud"], label: "UpCloud" },
  { keywords: ["hostinger"], label: "Hostinger" },
  { keywords: ["equinix"], label: "Equinix" },
  { keywords: ["gcore"], label: "Gcore" },
  { keywords: ["ionos"], label: "IONOS" },
  { keywords: ["racknerd"], label: "RackNerd" },
  { keywords: ["bandwagon"], label: "Bandwagon" },
  { keywords: ["colocrossing"], label: "ColoCrossing" },
  { keywords: ["buyvm", "frantech"], label: "BuyVM" },
];

function normalizeSampleCount(value: number): number {
  if (!Number.isFinite(value) || value < 0) return 0;
  return value;
}

function normalizeFailureCount(value: number): number {
  if (!Number.isFinite(value) || value <= 0) return 0;
  return Math.floor(value);
}

function normalizeSuccessRate(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.max(0, Math.min(1, value));
}

function highestSeverity(reasons: readonly NodeRiskReason[]): RiskSeverity {
  let severity: RiskSeverity = "unknown";
  for (const reason of reasons) {
    if (SEVERITY_RANK[reason.severity] > SEVERITY_RANK[severity]) {
      severity = reason.severity;
    }
  }
  return severity;
}

/**
 * Assess local node risk from already-recorded health samples.
 */
export function assessNodeRisk(node: NodeHealthNode): NodeRiskAssessment {
  if (!Number.isFinite(node.sampleCount) || node.sampleCount < MIN_RANKED_SAMPLES) {
    return {
      severity: "unknown",
      reasons: [
        {
          code: "insufficient-samples",
          severity: "unknown",
          params: {
            count: normalizeSampleCount(node.sampleCount),
            min: MIN_RANKED_SAMPLES,
          },
        },
      ],
      suggestSwitch: false,
    };
  }

  const reasons: NodeRiskReason[] = [];

  const failures = normalizeFailureCount(node.consecutiveFailures);
  if (failures >= 2) {
    reasons.push({
      code: "consecutive-failures",
      severity: "high",
      params: { count: failures },
    });
  } else if (failures === 1) {
    reasons.push({
      code: "consecutive-failures",
      severity: "medium",
      params: { count: 1 },
    });
  }

  const rate = normalizeSuccessRate(node.successRate);
  if (rate < LOW_SUCCESS_RATE_THRESHOLD) {
    reasons.push({
      code: "low-success-rate",
      severity: "high",
      params: { percent: Math.round(rate * 100) },
    });
  } else if (rate < MEDIUM_SUCCESS_RATE_THRESHOLD) {
    reasons.push({
      code: "low-success-rate",
      severity: "medium",
      params: { percent: Math.round(rate * 100) },
    });
  }

  if (
    node.p95DelayMs !== null &&
    Number.isFinite(node.p95DelayMs) &&
    node.p95DelayMs >= HIGH_P95_THRESHOLD_MS
  ) {
    reasons.push({
      code: "high-p95",
      severity: "medium",
      params: { ms: Math.round(node.p95DelayMs) },
    });
  }

  if (
    node.jitterMs !== null &&
    Number.isFinite(node.jitterMs) &&
    node.jitterMs >= HIGH_JITTER_THRESHOLD_MS
  ) {
    reasons.push({
      code: "high-jitter",
      severity: "medium",
      params: { ms: Math.round(node.jitterMs) },
    });
  }

  if (reasons.length === 0) {
    return {
      severity: "low",
      reasons: [{ code: "healthy", severity: "low" }],
      suggestSwitch: false,
    };
  }

  const severity = highestSeverity(reasons);
  return {
    severity,
    reasons,
    suggestSwitch: severity === "high" || severity === "medium",
  };
}

/**
 * Match an ASN organization string against a static local list of hosting providers.
 */
export function matchDatacenterProvider(asnOrg: string): string | null {
  const normalized = asnOrg.trim().toLowerCase();
  if (!normalized) return null;
  if (RESIDENTIAL_KEYWORDS.some((keyword) => normalized.includes(keyword))) {
    return null;
  }

  for (const provider of DATACENTER_PROVIDERS) {
    if (provider.keywords.some((keyword) => normalized.includes(keyword))) {
      return provider.label;
    }
  }
  return null;
}

function unknownExitRisk(code: ExitRiskReasonCode): ExitRiskAssessment {
  return {
    severity: "unknown",
    reasons: [{ code, severity: "unknown" }],
    isDatacenter: false,
  };
}

/**
 * Assess exit IP/ASN risk using only locally available egress diagnostics and ASN database data.
 */
export function assessExitRisk(egress: DiagnosticEgressIpStage): ExitRiskAssessment {
  if (egress.error || !egress.ip) {
    return unknownExitRisk("exit-unavailable");
  }

  if (egress.asn === null) {
    return unknownExitRisk(egress.asnDbAvailable ? "asn-not-found" : "asn-unavailable");
  }

  const org = egress.asnOrg?.trim() ?? "";
  if (!org) {
    return unknownExitRisk("asn-unavailable");
  }

  const provider = matchDatacenterProvider(org);
  if (provider) {
    return {
      severity: "medium",
      reasons: [
        {
          code: "datacenter-asn",
          severity: "medium",
          params: { provider, asn: egress.asn },
        },
      ],
      isDatacenter: true,
    };
  }

  return {
    severity: "low",
    reasons: [
      {
        code: "residential-or-other",
        severity: "low",
        params: { asn: egress.asn },
      },
    ],
    isDatacenter: false,
  };
}

/**
 * Select healthy, confident alternative nodes ranked best-first, excluding the current node.
 */
export function selectSwitchCandidates(
  currentNode: string | null,
  nodes: readonly NodeHealthNode[],
  limit = DEFAULT_SWITCH_CANDIDATE_LIMIT,
  isEligible?: (entry: RankedNodeHealth) => boolean
): RankedNodeHealth[] {
  const max = Number.isFinite(limit)
    ? Math.max(1, Math.floor(limit))
    : DEFAULT_SWITCH_CANDIDATE_LIMIT;

  const ranked = rankNodesForLeaderboard(nodes);
  const candidates: RankedNodeHealth[] = [];
  for (const entry of ranked) {
    if (candidates.length >= max) break;
    if (currentNode && entry.node.node === currentNode) continue;
    if (entry.lowConfidence) continue;
    if (assessNodeRisk(entry.node).severity !== "low") continue;
    if (isEligible && !isEligible(entry)) continue;
    candidates.push(entry);
  }
  return candidates;
}
