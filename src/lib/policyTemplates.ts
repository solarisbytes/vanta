import i18n from "@/i18n";
import { createPolicyId, createRuleId } from "@/lib/policyDraft";
import { BUILTIN_TARGETS } from "@/lib/policyModel";
import type { OverrideFileV2, Policy, PolicyTopology, Rule } from "@/types/vanta";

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

export type ScenarioPresetId = "ai" | "streaming" | "gaming";

export interface ScenarioPresetSpec {
  id: ScenarioPresetId;
  nameKey:
    | "policies.templates.ai.defaultName"
    | "policies.templates.streaming.defaultName"
    | "policies.templates.gaming.defaultName";
  shortLabelKey:
    | "policies.templates.ai.shortLabel"
    | "policies.templates.streaming.shortLabel"
    | "policies.templates.gaming.shortLabel";
  descriptionKey:
    | "policies.templates.ai.description"
    | "policies.templates.streaming.description"
    | "policies.templates.gaming.description";
  domains: readonly string[];
  includeRegions: readonly string[];
  excludeRegions: readonly string[];
  scheduler: Policy["scheduler"];
}

const SCENARIO_PRESET_BY_ID: Readonly<Record<ScenarioPresetId, ScenarioPresetSpec>> = {
  ai: {
    id: "ai",
    nameKey: "policies.templates.ai.defaultName",
    shortLabelKey: "policies.templates.ai.shortLabel",
    descriptionKey: "policies.templates.ai.description",
    domains: [
      "openai.com",
      "chatgpt.com",
      "oaistatic.com",
      "oaiusercontent.com",
      "claude.ai",
      "anthropic.com",
      "gemini.google.com",
      "aistudio.google.com",
      "perplexity.ai",
      "cursor.sh",
    ],
    includeRegions: ["美国", "US", "日本", "JP", "新加坡", "SG"],
    excludeRegions: ["香港", "HK", "Hong"],
    scheduler: { kind: "url-test", interval: 600, tolerance: 150 },
  },
  streaming: {
    id: "streaming",
    nameKey: "policies.templates.streaming.defaultName",
    shortLabelKey: "policies.templates.streaming.shortLabel",
    descriptionKey: "policies.templates.streaming.description",
    domains: [
      "netflix.com",
      "nflxvideo.net",
      "disneyplus.com",
      "youtube.com",
      "googlevideo.com",
      "spotify.com",
      "hbo.com",
      "twitch.tv",
    ],
    includeRegions: ["香港", "HK", "台湾", "TW", "新加坡", "SG", "日本", "JP", "美国", "US"],
    excludeRegions: [],
    scheduler: { kind: "fallback", interval: 300 },
  },
  gaming: {
    id: "gaming",
    nameKey: "policies.templates.gaming.defaultName",
    shortLabelKey: "policies.templates.gaming.shortLabel",
    descriptionKey: "policies.templates.gaming.description",
    domains: [
      "steampowered.com",
      "steamcommunity.com",
      "discord.com",
      "discord.gg",
      "riotgames.com",
      "epicgames.com",
      "battle.net",
    ],
    includeRegions: ["香港", "HK", "日本", "JP", "新加坡", "SG", "台湾", "TW", "韩国", "KR"],
    excludeRegions: [],
    scheduler: { kind: "url-test", interval: 300, tolerance: 80 },
  },
};

export const SCENARIO_PRESETS: readonly ScenarioPresetSpec[] = [
  SCENARIO_PRESET_BY_ID.ai,
  SCENARIO_PRESET_BY_ID.streaming,
  SCENARIO_PRESET_BY_ID.gaming,
];

export function normalizeRuleConditionKey(condition: string): string {
  const trimmed = condition.trim();
  const commaIdx = trimmed.indexOf(",");
  if (commaIdx < 0) return trimmed.toLowerCase();
  return `${trimmed.slice(0, commaIdx).trim().toLowerCase()},${trimmed
    .slice(commaIdx + 1)
    .trim()
    .toLowerCase()}`;
}

export interface ScenarioPresetBundle {
  policy: Policy;
  rules: Rule[];
}

export function createScenarioPresetBundle(
  presetId: ScenarioPresetId,
  draft: OverrideFileV2,
  topology: PolicyTopology | null | undefined
): ScenarioPresetBundle {
  const spec = SCENARIO_PRESET_BY_ID[presetId];
  const policyId = createPolicyId();
  const policy: Policy = {
    id: policyId,
    name: allocateUniquePolicyName(i18n.t(spec.nameKey), draft, topology),
    enabled: true,
    egress: {
      kind: "filter",
      include: [...spec.includeRegions],
      exclude: [...spec.excludeRegions],
    },
    scheduler: { ...spec.scheduler },
    mergedGroups: [],
    matchedRules: [],
    placements: [],
  };
  const rules: Rule[] = spec.domains.map((domain) => ({
    id: createRuleId(),
    condition: `DOMAIN-SUFFIX,${domain}`,
    target: { kind: "policy", id: policyId },
    modifiers: [],
    enabled: true,
  }));
  return { policy, rules };
}

export interface ApplyScenarioPresetsResult {
  next: OverrideFileV2;
  addedPolicies: Policy[];
  addedRuleCount: number;
  skippedRuleCount: number;
}

export function applyScenarioPresetsToOverrides(
  base: OverrideFileV2,
  presetIds: readonly ScenarioPresetId[],
  topology: PolicyTopology | null | undefined
): ApplyScenarioPresetsResult {
  const uniquePresetIds = Array.from(new Set(presetIds));

  const existingConditions = new Set(
    base.rules.filter((r) => r.enabled).map((r) => normalizeRuleConditionKey(r.condition))
  );
  const addedPolicies: Policy[] = [];
  const addedRules: Rule[] = [];
  let skippedRuleCount = 0;

  for (const presetId of uniquePresetIds) {
    const draftForNaming: OverrideFileV2 = {
      version: 2,
      policies: [...addedPolicies, ...base.policies],
      rules: [...addedRules, ...base.rules],
    };
    const bundle = createScenarioPresetBundle(presetId, draftForNaming, topology);
    const rulesToAdd: Rule[] = [];
    for (const rule of bundle.rules) {
      const key = normalizeRuleConditionKey(rule.condition);
      if (existingConditions.has(key)) {
        skippedRuleCount += 1;
        continue;
      }
      existingConditions.add(key);
      rulesToAdd.push(rule);
    }
    if (rulesToAdd.length === 0) continue;
    addedPolicies.push(bundle.policy);
    addedRules.push(...rulesToAdd);
  }

  const next: OverrideFileV2 = {
    version: 2,
    policies: [...addedPolicies, ...base.policies],
    rules: [...addedRules, ...base.rules],
  };

  return {
    next,
    addedPolicies,
    addedRuleCount: addedRules.length,
    skippedRuleCount,
  };
}
