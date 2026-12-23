import { describe, expect, it } from "vitest";
import { validateRuleCondition } from "@/lib/ruleMatching";
import { describeCondition } from "@/lib/ruleRuntime";
import {
  planRuleTemplateApplication,
  RULE_TEMPLATE_BY_ID,
  RULE_TEMPLATES,
  type RuleTemplateId,
} from "./ruleTemplates";
import type { Rule, TargetRef } from "@/types/vanta";

function makeRule(id: string, condition: string, overrides: Partial<Rule> = {}): Rule {
  return {
    id,
    condition,
    target: { kind: "builtin", name: "DIRECT" },
    modifiers: [],
    enabled: true,
    ...overrides,
  };
}

describe("RULE_TEMPLATES", () => {
  it("defines all 6 curated templates with expected counts, targets, and i18n keys", () => {
    const expected: Record<
      RuleTemplateId,
      { count: number; category: "direct" | "proxy"; target: TargetRef }
    > = {
      "domestic-direct": {
        count: 16,
        category: "direct",
        target: { kind: "builtin", name: "DIRECT" },
      },
      "cn-finance-direct": {
        count: 9,
        category: "direct",
        target: { kind: "builtin", name: "DIRECT" },
      },
      "apple-cn-direct": {
        count: 5,
        category: "direct",
        target: { kind: "builtin", name: "DIRECT" },
      },
      "ai-proxy": {
        count: 10,
        category: "proxy",
        target: { kind: "mainGroup" },
      },
      "streaming-proxy": {
        count: 8,
        category: "proxy",
        target: { kind: "mainGroup" },
      },
      "lan-direct": {
        count: 6,
        category: "direct",
        target: { kind: "builtin", name: "DIRECT" },
      },
    };

    expect(RULE_TEMPLATES).toHaveLength(6);
    expect(RULE_TEMPLATES.map((t) => t.id)).toEqual(Object.keys(expected));

    for (const template of RULE_TEMPLATES) {
      const spec = expected[template.id];
      expect(RULE_TEMPLATE_BY_ID[template.id]).toBe(template);
      expect(template.entries).toHaveLength(spec.count);
      expect(template.category).toBe(spec.category);
      expect(template.defaultTarget).toEqual(spec.target);
      expect(template.nameKey).toBe(`rules.templates.items.${template.id}.name`);
      expect(template.descriptionKey).toBe(`rules.templates.items.${template.id}.description`);
    }
  });

  it("contains only valid Mihomo rule conditions across all templates", () => {
    for (const template of RULE_TEMPLATES) {
      const targetName =
        template.defaultTarget.kind === "builtin" ? template.defaultTarget.name : "PROXY";
      for (const entry of template.entries) {
        const { type, payload } = describeCondition(entry.condition);
        expect(type.length).toBeGreaterThan(0);
        expect(payload.length).toBeGreaterThan(0);
        const error = validateRuleCondition(type, payload, targetName, entry.modifiers?.join(","));
        expect(error, `invalid entry ${entry.condition} in ${template.id}`).toBeNull();
      }
    }
  });

  it("marks LAN IP-CIDR entries with no-resolve modifier", () => {
    const lan = RULE_TEMPLATE_BY_ID["lan-direct"];
    const cidrEntries = lan.entries.filter((e) => e.condition.startsWith("IP-CIDR,"));
    const domainEntries = lan.entries.filter((e) => e.condition.startsWith("DOMAIN-SUFFIX,"));
    expect(cidrEntries).toHaveLength(4);
    expect(domainEntries).toHaveLength(2);
    for (const entry of cidrEntries) {
      expect(entry.modifiers).toEqual(["no-resolve"]);
    }
    for (const entry of domainEntries) {
      expect(entry.modifiers).toBeUndefined();
    }
  });
});

describe("planRuleTemplateApplication", () => {
  it("plans all rules for an empty draft with unique IDs and cloned modifiers", () => {
    const plan = planRuleTemplateApplication("lan-direct", []);
    expect(plan.totalCount).toBe(6);
    expect(plan.skippedCount).toBe(0);
    expect(plan.rulesToAdd).toHaveLength(6);

    const ids = new Set(plan.rulesToAdd.map((r) => r.id));
    expect(ids.size).toBe(6);
    for (const rule of plan.rulesToAdd) {
      expect(rule.id).toMatch(/^rule-/);
      expect(rule.enabled).toBe(true);
      expect(rule.target).toEqual({ kind: "builtin", name: "DIRECT" });
    }
    const cidrRule = plan.rulesToAdd.find((r) => r.condition === "IP-CIDR,192.168.0.0/16");
    expect(cidrRule?.modifiers).toEqual(["no-resolve"]);
  });

  it("deduplicates against enabled rules case-insensitively and ignores whitespace differences", () => {
    const existing: Rule[] = [
      makeRule("e1", "domain-suffix, JD.COM "),
      makeRule("e2", "DOMAIN-SUFFIX,taobao.com"),
      makeRule("e3", "DOMAIN-SUFFIX,unrelated.example"),
    ];

    const plan = planRuleTemplateApplication("domestic-direct", existing);
    expect(plan.totalCount).toBe(16);
    expect(plan.skippedCount).toBe(2);
    expect(plan.rulesToAdd).toHaveLength(14);
    expect(plan.rulesToAdd.some((r) => r.condition === "DOMAIN-SUFFIX,jd.com")).toBe(false);
    expect(plan.rulesToAdd.some((r) => r.condition === "DOMAIN-SUFFIX,taobao.com")).toBe(false);
  });

  it("does not let disabled existing rules suppress adding template rules", () => {
    const existing: Rule[] = [
      makeRule("d1", "DOMAIN-SUFFIX,aaplimg.com", { enabled: false }),
      makeRule("e1", "DOMAIN-SUFFIX,mzstatic.com", { enabled: true }),
    ];

    const plan = planRuleTemplateApplication("apple-cn-direct", existing);
    expect(plan.totalCount).toBe(5);
    expect(plan.skippedCount).toBe(1);
    expect(plan.rulesToAdd).toHaveLength(4);
    expect(plan.rulesToAdd.some((r) => r.condition === "DOMAIN-SUFFIX,aaplimg.com")).toBe(true);
    expect(plan.rulesToAdd.some((r) => r.condition === "DOMAIN-SUFFIX,mzstatic.com")).toBe(false);
  });

  it("returns zero rulesToAdd when every template rule is already enabled", () => {
    const existing = RULE_TEMPLATE_BY_ID["apple-cn-direct"].entries.map((entry, idx) =>
      makeRule(`r-${idx}`, entry.condition)
    );
    const plan = planRuleTemplateApplication("apple-cn-direct", existing);
    expect(plan.rulesToAdd).toEqual([]);
    expect(plan.skippedCount).toBe(5);
    expect(plan.totalCount).toBe(5);
  });

  it("applies targetOverride to all generated rules without mutating template defaults", () => {
    const override: TargetRef = { kind: "policy", id: "pol-ai-us" };
    const plan = planRuleTemplateApplication("ai-proxy", [], override);
    expect(plan.rulesToAdd).toHaveLength(10);
    for (const rule of plan.rulesToAdd) {
      expect(rule.target).toEqual(override);
      expect(rule.target).not.toBe(override);
    }
    expect(RULE_TEMPLATE_BY_ID["ai-proxy"].defaultTarget).toEqual({ kind: "mainGroup" });
  });
});
