import i18n from "@/i18n";
import { createPolicyId } from "@/lib/policyDraft";
import { BUILTIN_TARGETS } from "@/lib/policyModel";
import type { OverrideFileV2, Policy, PolicyTopology } from "@/types/vanta";

export interface RegionTokenPreset {
  id: string;
  labelKey:
    | "policies.regions.hk"
    | "policies.regions.tw"
    | "policies.regions.jp"
    | "policies.regions.sg"
    | "policies.regions.us"
    | "policies.regions.eu"
    | "policies.regions.kr";
  tokens: readonly string[];
}

export const REGION_TOKEN_PRESETS: readonly RegionTokenPreset[] = [
  { id: "hk", labelKey: "policies.regions.hk", tokens: ["香港", "HK", "Hong"] },
  { id: "tw", labelKey: "policies.regions.tw", tokens: ["台湾", "TW", "Taiwan"] },
  { id: "jp", labelKey: "policies.regions.jp", tokens: ["日本", "JP", "Japan"] },
  { id: "sg", labelKey: "policies.regions.sg", tokens: ["新加坡", "SG", "Singapore"] },
  { id: "us", labelKey: "policies.regions.us", tokens: ["美国", "US", "United States"] },
  { id: "eu", labelKey: "policies.regions.eu", tokens: ["欧洲", "EU", "DE", "UK", "FR"] },
  { id: "kr", labelKey: "policies.regions.kr", tokens: ["韩国", "KR", "Korea"] },
];

export const COMMON_SERVICE_DOMAINS: readonly string[] = [
  "openai.com",
  "claude.ai",
  "anthropic.com",
  "github.com",
  "google.com",
  "youtube.com",
  "netflix.com",
];

/**
 * Allocate a unique policy name avoiding builtins, existing policies (enabled & disabled),
 * profile/synthetic groups, and static nodes.
 */
export function allocateUniquePolicyName(
  base: string,
  draft: OverrideFileV2,
  topology: PolicyTopology | null | undefined
): string {
  const taken = new Set<string>();
  for (const b of BUILTIN_TARGETS) taken.add(b.toUpperCase());
  for (const p of draft.policies) {
    const trimmed = p.name.trim();
    if (trimmed) taken.add(trimmed.toUpperCase());
  }
  for (const g of topology?.groupNames ?? []) taken.add(g.trim().toUpperCase());
  for (const n of topology?.staticNodes ?? []) taken.add(n.trim().toUpperCase());

  const cleanBase = base.trim().replace(/[,\r\n]/g, " ") || "Policy";
  if (!taken.has(cleanBase.toUpperCase())) return cleanBase;

  let index = 2;
  while (index < 1000) {
    const candidate = `${cleanBase} ${index}`;
    if (!taken.has(candidate.toUpperCase())) return candidate;
    index += 1;
  }
  return `${cleanBase} ${Date.now()}`;
}

export type PolicyTemplateId = "traffic" | "group" | "blank";

export type SchedulerPresetId = "url-test" | "fallback";

export function applySchedulerPreset(policy: Policy, preset: SchedulerPresetId): Policy {
  const scheduler: Policy["scheduler"] =
    preset === "fallback"
      ? { kind: "fallback", interval: 300, url: null }
      : { kind: "url-test", interval: 600, tolerance: 150, url: null };
  return { ...policy, scheduler };
}

export interface TemplateResult {
  policy: Policy;
  focusNewRule: boolean;
  missingParentGroup: boolean;
}

/** Build a ready-to-edit valid policy draft from an intent template. Never writes empty invalid rules. */
export function createPolicyFromTemplate(
  templateId: PolicyTemplateId,
  draft: OverrideFileV2,
  topology: PolicyTopology | null | undefined
): TemplateResult {
  const hasParent = Boolean(topology?.mainGroup);
  const placements = hasParent
    ? [{ parent: { kind: "mainGroup" as const }, position: { kind: "first" as const } }]
    : [];

  if (templateId === "traffic") {
    return {
      policy: {
        id: createPolicyId(),
        name: allocateUniquePolicyName(
          i18n.t("policies.templates.traffic.defaultName"),
          draft,
          topology
        ),
        enabled: true,
        egress: {
          kind: "filter",
          include: ["美国", "US", "日本", "JP", "新加坡", "SG"],
          exclude: [],
        },
        scheduler: { kind: "url-test", interval: 600, tolerance: 150 },
        mergedGroups: [],
        matchedRules: [],
        placements: [],
      },
      focusNewRule: true,
      missingParentGroup: false,
    };
  }

  if (templateId === "group") {
    return {
      policy: {
        id: createPolicyId(),
        name: allocateUniquePolicyName(
          i18n.t("policies.templates.group.defaultName"),
          draft,
          topology
        ),
        enabled: true,
        egress: {
          kind: "filter",
          include: ["香港", "HK", "Hong"],
          exclude: [],
        },
        scheduler: { kind: "url-test", interval: 600, tolerance: 150 },
        mergedGroups: [],
        matchedRules: [],
        placements,
      },
      focusNewRule: false,
      missingParentGroup: !hasParent,
    };
  }

  return {
    policy: {
      id: createPolicyId(),
      name: allocateUniquePolicyName(
        i18n.t("policies.templates.blank.defaultName"),
        draft,
        topology
      ),
      enabled: true,
      egress: {
        kind: "filter",
        include: [],
        exclude: [],
      },
      scheduler: { kind: "select" },
      mergedGroups: [],
      matchedRules: [],
      placements: [],
    },
    focusNewRule: false,
    missingParentGroup: false,
  };
}
