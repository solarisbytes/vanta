import { describe, expect, it } from "vitest";
import i18n from "@/i18n";
import enUS from "@/i18n/locales/en-US.json";
import zhCN from "@/i18n/locales/zh-CN.json";
import { EMPTY_OVERRIDES_V2 } from "./policyDraft";
import { validateDraftLocally } from "./policyModel";
import {
  applyScenarioPresetsToOverrides,
  createScenarioPresetBundle,
  SCENARIO_PRESETS,
  type ScenarioPresetId,
} from "./policyTemplates";
import type { OverrideFileV2, Policy, PolicyTopology, Rule } from "@/types/vanta";

const topology: PolicyTopology = {
  mainGroup: "PROXY",
  sources: [],
  syntheticGroups: [{ name: "PROXY", kind: "primary" }],
  groupNames: ["PROXY", "流媒体"],
  validTargets: ["PROXY", "DIRECT", "流媒体"],
  staticNodes: ["HK-01", "US-01", "JP-01", "SG-01", "TW-01", "KR-01"],
  hasProxyProviders: false,
  proxyProviderKeys: [],
  groupMembers: {},
  profileRulesByTarget: {},
};

function makePolicy(id: string, name: string, overrides: Partial<Policy> = {}): Policy {
  return {
    id,
    name,
    enabled: true,
    egress: { kind: "filter", include: ["US"], exclude: [] },
    scheduler: { kind: "select" },
    mergedGroups: [],
    matchedRules: [],
    placements: [],
    ...overrides,
  };
}

function makeRule(id: string, condition: string, overrides: Partial<Rule> = {}): Rule {
  return {
    id,
    condition,
    target: { kind: "mainGroup" },
    modifiers: [],
    enabled: true,
    ...overrides,
  };
}

describe("SCENARIO_PRESETS & createScenarioPresetBundle", () => {
  it("defines ai, streaming, and gaming presets with matching zh-CN and en-US locale keys", () => {
    expect(SCENARIO_PRESETS.map((p) => p.id)).toEqual(["ai", "streaming", "gaming"]);

    for (const preset of SCENARIO_PRESETS) {
      const zhEntry = zhCN.policies.templates[preset.id];
      const enEntry = enUS.policies.templates[preset.id];
      expect(Object.keys(zhEntry).sort()).toEqual(Object.keys(enEntry).sort());
      expect(zhEntry.defaultName.trim().length).toBeGreaterThan(0);
      expect(zhEntry.shortLabel.trim().length).toBeGreaterThan(0);
      expect(zhEntry.description.trim().length).toBeGreaterThan(0);
      expect(enEntry.defaultName.trim().length).toBeGreaterThan(0);
      expect(enEntry.shortLabel.trim().length).toBeGreaterThan(0);
      expect(enEntry.description.trim().length).toBeGreaterThan(0);
    }
  });

  it("builds a valid AI preset bundle that excludes HK tokens and passes local validation", () => {
    const bundle = createScenarioPresetBundle("ai", EMPTY_OVERRIDES_V2, topology);

    expect(bundle.policy.id).toMatch(/^pol-/);
    expect(bundle.policy.enabled).toBe(true);
    expect(bundle.policy.name).toBe(i18n.t("policies.templates.ai.defaultName"));
    expect(bundle.policy.egress).toEqual({
      kind: "filter",
      include: ["美国", "US", "日本", "JP", "新加坡", "SG"],
      exclude: ["香港", "HK", "Hong"],
    });
    expect(bundle.policy.scheduler).toEqual({ kind: "url-test", interval: 600, tolerance: 150 });
    expect(bundle.policy.mergedGroups).toEqual([]);
    expect(bundle.policy.matchedRules).toEqual([]);
    expect(bundle.policy.placements).toEqual([]);

    expect(bundle.rules.map((r) => r.condition)).toEqual([
      "DOMAIN-SUFFIX,openai.com",
      "DOMAIN-SUFFIX,chatgpt.com",
      "DOMAIN-SUFFIX,oaistatic.com",
      "DOMAIN-SUFFIX,oaiusercontent.com",
      "DOMAIN-SUFFIX,claude.ai",
      "DOMAIN-SUFFIX,anthropic.com",
      "DOMAIN-SUFFIX,gemini.google.com",
      "DOMAIN-SUFFIX,aistudio.google.com",
      "DOMAIN-SUFFIX,perplexity.ai",
      "DOMAIN-SUFFIX,cursor.sh",
    ]);
    for (const rule of bundle.rules) {
      expect(rule.id).toMatch(/^rule-/);
      expect(rule.enabled).toBe(true);
      expect(rule.modifiers).toEqual([]);
      expect(rule.target).toEqual({ kind: "policy", id: bundle.policy.id });
    }

    const draft: OverrideFileV2 = {
      version: 2,
      policies: [bundle.policy],
      rules: bundle.rules,
    };
    const diags = validateDraftLocally(draft, topology);
    expect(diags).toEqual([]);
  });

  it("builds valid streaming and gaming preset bundles with expected egress and schedulers", () => {
    const streaming = createScenarioPresetBundle("streaming", EMPTY_OVERRIDES_V2, topology);
    expect(streaming.policy.name).toBe(`${i18n.t("policies.templates.streaming.defaultName")} 2`);
    expect(streaming.policy.egress).toEqual({
      kind: "filter",
      include: ["香港", "HK", "台湾", "TW", "新加坡", "SG", "日本", "JP", "美国", "US"],
      exclude: [],
    });
    expect(streaming.policy.scheduler).toEqual({ kind: "fallback", interval: 300 });
    expect(streaming.rules.map((r) => r.condition)).toEqual([
      "DOMAIN-SUFFIX,netflix.com",
      "DOMAIN-SUFFIX,nflxvideo.net",
      "DOMAIN-SUFFIX,disneyplus.com",
      "DOMAIN-SUFFIX,youtube.com",
      "DOMAIN-SUFFIX,googlevideo.com",
      "DOMAIN-SUFFIX,spotify.com",
      "DOMAIN-SUFFIX,hbo.com",
      "DOMAIN-SUFFIX,twitch.tv",
    ]);
    expect(
      validateDraftLocally(
        { version: 2, policies: [streaming.policy], rules: streaming.rules },
        topology
      )
    ).toEqual([]);

    const gaming = createScenarioPresetBundle("gaming", EMPTY_OVERRIDES_V2, topology);
    expect(gaming.policy.name).toBe(i18n.t("policies.templates.gaming.defaultName"));
    expect(gaming.policy.egress).toEqual({
      kind: "filter",
      include: ["香港", "HK", "日本", "JP", "新加坡", "SG", "台湾", "TW", "韩国", "KR"],
      exclude: [],
    });
    expect(gaming.policy.scheduler).toEqual({ kind: "url-test", interval: 300, tolerance: 80 });
    expect(gaming.rules.map((r) => r.condition)).toEqual([
      "DOMAIN-SUFFIX,steampowered.com",
      "DOMAIN-SUFFIX,steamcommunity.com",
      "DOMAIN-SUFFIX,discord.com",
      "DOMAIN-SUFFIX,discord.gg",
      "DOMAIN-SUFFIX,riotgames.com",
      "DOMAIN-SUFFIX,epicgames.com",
      "DOMAIN-SUFFIX,battle.net",
    ]);
    expect(
      validateDraftLocally({ version: 2, policies: [gaming.policy], rules: gaming.rules }, topology)
    ).toEqual([]);
  });

  it("does not expose mutable references to preset constants", () => {
    const first = createScenarioPresetBundle("ai", EMPTY_OVERRIDES_V2, null);
    if (first.policy.egress.kind === "filter") {
      first.policy.egress.include.push("MUTATED");
      first.policy.egress.exclude.push("MUTATED");
    }
    const second = createScenarioPresetBundle("ai", EMPTY_OVERRIDES_V2, null);
    if (second.policy.egress.kind === "filter") {
      expect(second.policy.egress.include).not.toContain("MUTATED");
      expect(second.policy.egress.exclude).not.toContain("MUTATED");
    }
  });
});

describe("applyScenarioPresetsToOverrides", () => {
  it("applies multiple presets, deduplicates repeated presetIds, resolves name collisions, and keeps base immutable", () => {
    const existingPolicy = makePolicy(
      "pol-existing01",
      i18n.t("policies.templates.ai.defaultName")
    );
    const existingRule = makeRule("rule-existing01", "  domain-suffix, OpenAI.com  ");
    const base: OverrideFileV2 = {
      version: 2,
      policies: [existingPolicy],
      rules: [existingRule],
    };
    const baseSnapshot = structuredClone(base);

    const ids: ScenarioPresetId[] = ["ai", "gaming", "ai"];
    const result = applyScenarioPresetsToOverrides(base, ids, topology);

    expect(base).toEqual(baseSnapshot);
    expect(result.addedPolicies).toHaveLength(2);
    expect(result.addedPolicies[0].name).toBe(`${i18n.t("policies.templates.ai.defaultName")} 2`);
    expect(result.addedPolicies[1].name).toBe(i18n.t("policies.templates.gaming.defaultName"));
    expect(result.skippedRuleCount).toBe(1);
    expect(result.addedRuleCount).toBe(9 + 7);
    expect(result.next.version).toBe(2);
    expect(result.next.policies).toHaveLength(3);
    expect(result.next.policies[0].id).toBe(result.addedPolicies[0].id);
    expect(result.next.policies[1].id).toBe(result.addedPolicies[1].id);
    expect(result.next.policies[2].id).toBe(existingPolicy.id);
    expect(result.next.rules).toHaveLength(1 + 9 + 7);
    expect(
      result.next.rules.filter((r) => r.condition.toLowerCase().includes("openai.com"))
    ).toHaveLength(1);
  });

  it("skips creating an unused policy when all preset domains already exist in base.rules", () => {
    const gamingSpec = SCENARIO_PRESETS.find((p) => p.id === "gaming")!;
    const base: OverrideFileV2 = {
      version: 2,
      policies: [],
      rules: gamingSpec.domains.map((domain, idx) =>
        makeRule(`rule-pre0000${idx}`, `DOMAIN-SUFFIX,${domain.toUpperCase()}`)
      ),
    };

    const result = applyScenarioPresetsToOverrides(base, ["gaming"], topology);

    expect(result.addedPolicies).toEqual([]);
    expect(result.addedRuleCount).toBe(0);
    expect(result.skippedRuleCount).toBe(gamingSpec.domains.length);
    expect(result.next.policies).toEqual([]);
    expect(result.next.rules).toHaveLength(gamingSpec.domains.length);
    expect(
      validateDraftLocally(result.next, topology).filter((d) => d.code === "policy-unused")
    ).toEqual([]);
  });

  it("ignores disabled custom rules when deduplicating scenario presets", () => {
    const disabledRule = makeRule("rule-disabled01", "DOMAIN-SUFFIX,openai.com", {
      enabled: false,
    });
    const base: OverrideFileV2 = {
      version: 2,
      policies: [],
      rules: [disabledRule],
    };

    const result = applyScenarioPresetsToOverrides(base, ["ai"], null);

    expect(result.addedPolicies).toHaveLength(1);
    const newPolicyId = result.addedPolicies[0].id;
    expect(result.skippedRuleCount).toBe(0);
    expect(result.addedRuleCount).toBe(10);
    expect(
      result.next.rules.some(
        (r) =>
          r.enabled &&
          r.condition === "DOMAIN-SUFFIX,openai.com" &&
          r.target.kind === "policy" &&
          r.target.id === newPolicyId
      )
    ).toBe(true);
    expect(result.next.rules.some((r) => r.id === disabledRule.id && !r.enabled)).toBe(true);
  });

  it("returns a clean copy when presetIds is empty", () => {
    const base: OverrideFileV2 = {
      version: 2,
      policies: [makePolicy("pol-base0001", "Existing")],
      rules: [makeRule("rule-base0001", "DOMAIN-SUFFIX,example.com")],
    };

    const result = applyScenarioPresetsToOverrides(base, [], topology);

    expect(result.addedPolicies).toEqual([]);
    expect(result.addedRuleCount).toBe(0);
    expect(result.skippedRuleCount).toBe(0);
    expect(result.next).toEqual(base);
    expect(result.next).not.toBe(base);
    expect(result.next.policies).not.toBe(base.policies);
    expect(result.next.rules).not.toBe(base.rules);
  });
});

function flattenLocaleLeaves(node: Record<string, unknown>, prefix = ""): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [key, value] of Object.entries(node)) {
    const fullKey = prefix ? `${prefix}.${key}` : key;
    if (value && typeof value === "object" && !Array.isArray(value)) {
      Object.assign(out, flattenLocaleLeaves(value as Record<string, unknown>, fullKey));
    } else {
      out[fullKey] = String(value);
    }
  }
  return out;
}

function extractPlaceholders(template: string): string[] {
  const matches = template.matchAll(/\{\{\s*([^}\s]+)\s*\}\}/g);
  return [...new Set(Array.from(matches, (m) => m[1]))].sort();
}

describe("frontend locale parity", () => {
  it("keeps zh-CN.json and en-US.json leaf keys and interpolation placeholders strictly aligned", () => {
    const zhLeaves = flattenLocaleLeaves(zhCN as Record<string, unknown>);
    const enLeaves = flattenLocaleLeaves(enUS as Record<string, unknown>);

    const onlyInZh = Object.keys(zhLeaves).filter((k) => !(k in enLeaves));
    const onlyInEn = Object.keys(enLeaves).filter((k) => !(k in zhLeaves));
    expect(onlyInZh).toEqual([]);
    expect(onlyInEn).toEqual([]);

    const placeholderMismatches: Array<{ key: string; zh: string[]; en: string[] }> = [];
    for (const key of Object.keys(zhLeaves)) {
      const zhPlaceholders = extractPlaceholders(zhLeaves[key]);
      const enPlaceholders = extractPlaceholders(enLeaves[key]);
      if (JSON.stringify(zhPlaceholders) !== JSON.stringify(enPlaceholders)) {
        placeholderMismatches.push({ key, zh: zhPlaceholders, en: enPlaceholders });
      }
    }
    expect(placeholderMismatches).toEqual([]);
  });
});
