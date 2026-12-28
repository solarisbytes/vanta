import { describe, expect, it } from "vitest";
import i18n from "@/i18n";
import {
  applyDraftCommand,
  canonicalEqual,
  EMPTY_OVERRIDES_V2,
  countRuleChanges,
  findPolicyReferrers,
} from "./policyDraft";
import {
  allocateUniquePolicyName,
  applySchedulerPreset,
  createPolicyFromTemplate,
} from "./policyTemplates";
import type { OverrideFileV2, Policy, PolicyTopology, Rule } from "@/types/vanta";

const topology: PolicyTopology = {
  mainGroup: "PROXY",
  sources: [],
  syntheticGroups: [
    { name: "PROXY", kind: "primary" },
    { name: "AirportB", kind: "dedicated" },
  ],
  groupNames: ["PROXY", "AirportB", "HK Group"],
  validTargets: ["PROXY", "DIRECT", "AirportB", "HK Group"],
  staticNodes: ["US-Node", "HK-01"],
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
    egress: { kind: "filter", include: ["HK"], exclude: [] },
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

describe("applyDraftCommand", () => {
  it("handles policy create, update, toggle, and delete with reference cleanup", () => {
    const p1 = makePolicy("p1", "Base");
    const p2 = makePolicy("p2", "Child", {
      placements: [{ parent: { kind: "policy", id: "p1" }, position: { kind: "first" } }],
      egress: { kind: "manual", nodes: [{ kind: "policy", id: "p1" }] },
    });
    const p3 = makePolicy("p3", "Mixed", {
      egress: {
        kind: "manual",
        nodes: [
          { kind: "policy", id: "p1" },
          { kind: "node", name: "HK-01" },
        ],
      },
    });
    const rOwned = makeRule("r1", "DOMAIN-SUFFIX,openai.com", {
      target: { kind: "policy", id: "p1" },
    });
    const rOther = makeRule("r2", "DOMAIN-SUFFIX,example.com", {
      target: { kind: "builtin", name: "DIRECT" },
    });

    let draft = applyDraftCommand(EMPTY_OVERRIDES_V2, { type: "createPolicy", policy: p1 });
    draft = applyDraftCommand(draft, { type: "createPolicy", policy: p2 });
    draft = applyDraftCommand(draft, { type: "createPolicy", policy: p3 });
    draft = applyDraftCommand(draft, { type: "addRule", rule: rOwned });
    draft = applyDraftCommand(draft, { type: "addRule", rule: rOther, prepend: false });

    expect(draft.policies.map((p) => p.id)).toEqual(["p3", "p2", "p1"]);
    expect(draft.rules.map((r) => r.id)).toEqual(["r1", "r2"]);

    draft = applyDraftCommand(draft, { type: "updatePolicy", id: "p1", patch: { name: "Base 2" } });
    expect(draft.policies.find((p) => p.id === "p1")?.name).toBe("Base 2");

    draft = applyDraftCommand(draft, { type: "togglePolicy", id: "p1", enabled: false });
    expect(draft.policies.find((p) => p.id === "p1")?.enabled).toBe(false);

    const referrers = findPolicyReferrers(draft, "p1");
    expect(referrers.rules.map((r) => r.id)).toEqual(["r1"]);
    expect(referrers.placementPolicies.map((p) => p.id)).toEqual(["p2"]);
    expect(referrers.manualPolicies.map((p) => p.id).sort()).toEqual(["p2", "p3"]);
    expect(referrers.wouldBecomeEmptyPolicyIds).toEqual(["p2"]);

    draft = applyDraftCommand(draft, { type: "deletePolicy", id: "p1" });
    expect(draft.policies.map((p) => p.id).sort()).toEqual(["p2", "p3"]);
    expect(draft.rules.map((r) => r.id)).toEqual(["r2"]);
    expect(draft.policies.find((p) => p.id === "p2")?.placements).toEqual([]);
    expect(draft.policies.find((p) => p.id === "p2")?.egress).toEqual({
      kind: "manual",
      nodes: [],
    });
    expect(draft.policies.find((p) => p.id === "p3")?.egress).toEqual({
      kind: "manual",
      nodes: [{ kind: "node", name: "HK-01" }],
    });
  });

  it("handles rule add, update, toggle, move, reorder, and delete", () => {
    const r1 = makeRule("r1", "DOMAIN-SUFFIX,a.com");
    const r2 = makeRule("r2", "DOMAIN-SUFFIX,b.com");
    let draft = applyDraftCommand(EMPTY_OVERRIDES_V2, { type: "addRule", rule: r1 });
    draft = applyDraftCommand(draft, { type: "addRule", rule: r2, prepend: false });

    draft = applyDraftCommand(draft, {
      type: "updateRule",
      id: "r1",
      patch: { note: "  alpha  ", modifiers: [" no-resolve ", ""] },
    });
    expect(draft.rules[0].note).toBe("alpha");
    expect(draft.rules[0].modifiers).toEqual(["no-resolve"]);

    draft = applyDraftCommand(draft, { type: "toggleRule", id: "r1", enabled: false });
    expect(draft.rules[0].enabled).toBe(false);

    draft = applyDraftCommand(draft, { type: "moveRule", id: "r1", delta: 1 });
    expect(draft.rules.map((r) => r.id)).toEqual(["r2", "r1"]);

    draft = applyDraftCommand(draft, {
      type: "reorderRules",
      rules: [draft.rules[1], draft.rules[0]],
    });
    expect(draft.rules.map((r) => r.id)).toEqual(["r1", "r2"]);

    draft = applyDraftCommand(draft, { type: "deleteRule", id: "r1" });
    expect(draft.rules.map((r) => r.id)).toEqual(["r2"]);
  });

  it("handles addRules with prepend, append, normalization, and empty no-op", () => {
    const existing = makeRule("r0", "DOMAIN-SUFFIX,existing.com");
    const base = applyDraftCommand(EMPTY_OVERRIDES_V2, { type: "addRule", rule: existing });

    const unchanged = applyDraftCommand(base, { type: "addRules", rules: [] });
    expect(unchanged).toBe(base);

    const r1 = makeRule("r1", "DOMAIN-SUFFIX,first.com", {
      note: "  trimmed note  ",
      modifiers: [" no-resolve ", "", "  "],
    });
    const r2 = makeRule("r2", "DOMAIN-SUFFIX,second.com", {
      note: "   ",
      enabled: false,
    });

    const prepended = applyDraftCommand(base, { type: "addRules", rules: [r1, r2] });
    expect(prepended.rules.map((r) => r.id)).toEqual(["r1", "r2", "r0"]);
    expect(prepended.rules[0].note).toBe("trimmed note");
    expect(prepended.rules[0].modifiers).toEqual(["no-resolve"]);
    expect(prepended.rules[1].note).toBeUndefined();
    expect(prepended.rules[1].enabled).toBe(false);

    const r3 = makeRule("r3", "DOMAIN-SUFFIX,third.com");
    const r4 = makeRule("r4", "DOMAIN-SUFFIX,fourth.com");
    const appended = applyDraftCommand(prepended, {
      type: "addRules",
      rules: [r3, r4],
      prepend: false,
    });
    expect(appended.rules.map((r) => r.id)).toEqual(["r1", "r2", "r0", "r3", "r4"]);
  });
});

describe("policyTemplates", () => {
  it("allocates unique names avoiding builtins, existing policies, synthetic groups, and static nodes", () => {
    const draft: OverrideFileV2 = {
      version: 2,
      policies: [makePolicy("p1", "HK Group 2")],
      rules: [],
    };
    expect(allocateUniquePolicyName("DIRECT", draft, topology)).toBe("DIRECT 2");
    expect(allocateUniquePolicyName("AirportB", draft, topology)).toBe("AirportB 2");
    expect(allocateUniquePolicyName("US-Node", draft, topology)).toBe("US-Node 2");
    expect(allocateUniquePolicyName("HK Group", draft, topology)).toBe("HK Group 3");
  });

  it("creates traffic template with focusNewRule=true and no empty rules", () => {
    const res = createPolicyFromTemplate("traffic", EMPTY_OVERRIDES_V2, topology);
    expect(res.focusNewRule).toBe(true);
    expect(res.missingParentGroup).toBe(false);
    expect(res.policy.name).toBe(i18n.t("policies.templates.traffic.defaultName"));
    expect(res.policy.placements).toEqual([]);
    expect(res.policy.scheduler.kind).toBe("url-test");
  });

  it("applies native url-test and fallback scheduler presets without touching egress", () => {
    const base = makePolicy("p1", "P1", {
      egress: { kind: "filter", include: ["HK"], exclude: [] },
    });
    const urlTest = applySchedulerPreset(base, "url-test");
    expect(urlTest.scheduler).toEqual({
      kind: "url-test",
      interval: 600,
      tolerance: 150,
      url: null,
    });
    expect(urlTest.egress).toEqual(base.egress);
    const fallback = applySchedulerPreset(base, "fallback");
    expect(fallback.scheduler).toEqual({ kind: "fallback", interval: 300, url: null });
  });

  it("creates group and blank templates properly and flags missing mainGroup", () => {
    const noMain = { ...topology, mainGroup: "" };
    const groupRes = createPolicyFromTemplate("group", EMPTY_OVERRIDES_V2, noMain);
    expect(groupRes.focusNewRule).toBe(false);
    expect(groupRes.missingParentGroup).toBe(true);
    expect(groupRes.policy.placements).toEqual([]);

    const blankRes = createPolicyFromTemplate("blank", EMPTY_OVERRIDES_V2, topology);
    expect(blankRes.focusNewRule).toBe(false);
    expect(blankRes.missingParentGroup).toBe(false);
    expect(blankRes.policy.scheduler).toEqual({ kind: "select" });
    expect(blankRes.policy.egress).toEqual({ kind: "filter", include: [], exclude: [] });
  });
});

describe("canonicalEqual", () => {
  it("ignores key ordering and null/undefined optional fields", () => {
    const a: OverrideFileV2 = {
      version: 2,
      policies: [
        {
          id: "p1",
          name: "AI",
          enabled: true,
          egress: {
            kind: "filter",
            include: ["  HK ", "HK", "US"],
            exclude: [],
            customFilter: null,
            customExclude: "",
          },
          scheduler: { kind: "url-test", interval: 600, tolerance: 150, url: "  " },
          mergedGroups: [],
          matchedRules: [],
          placements: [],
        },
      ],
      rules: [
        {
          id: "r1",
          condition: "DOMAIN-SUFFIX,openai.com",
          target: { kind: "policy", id: "p1" },
          modifiers: [" no-resolve ", ""],
          enabled: true,
          note: "",
        },
      ],
    };

    const b: OverrideFileV2 = {
      rules: [
        {
          enabled: true,
          modifiers: ["no-resolve"],
          target: { id: "p1", kind: "policy" },
          condition: "DOMAIN-SUFFIX,openai.com",
          id: "r1",
        },
      ],
      policies: [
        {
          scheduler: { tolerance: 150, interval: 600, kind: "url-test" },
          egress: { exclude: [], include: ["HK", "US"], kind: "filter" },
          enabled: true,
          name: "AI",
          id: "p1",
          mergedGroups: [],
          matchedRules: [],
          placements: [],
        },
      ],
      version: 2,
    };

    expect(canonicalEqual(a, b)).toBe(true);
  });
});

describe("countRuleChanges", () => {
  const base: OverrideFileV2 = {
    ...EMPTY_OVERRIDES_V2,
    rules: [makeRule("r1", "DOMAIN-SUFFIX,a.com"), makeRule("r2", "DOMAIN-SUFFIX,b.com")],
  };

  it("returns 0 for identical drafts", () => {
    expect(countRuleChanges(base, { ...base, rules: [...base.rules] })).toBe(0);
  });

  it("counts added, removed and edited rules", () => {
    const next: OverrideFileV2 = {
      ...base,
      rules: [
        makeRule("r1", "DOMAIN-SUFFIX,a.com"),
        makeRule("r2", "DOMAIN-SUFFIX,changed.com"),
        makeRule("r3", "DOMAIN-SUFFIX,c.com"),
      ],
    };
    expect(countRuleChanges(base, next)).toBe(2);
    expect(countRuleChanges(next, base)).toBe(2);
  });

  it("ignores key order inside rule targets but tracks toggles and notes", () => {
    const reordered: OverrideFileV2 = {
      ...base,
      rules: [...base.rules, makeRule("r3", "DOMAIN-SUFFIX,c.com", { note: "why" })],
    };
    expect(countRuleChanges(base, reordered)).toBe(1);

    const toggled: OverrideFileV2 = {
      ...base,
      rules: [makeRule("r1", "DOMAIN-SUFFIX,a.com", { enabled: false }), base.rules[1]],
    };
    expect(countRuleChanges(base, toggled)).toBe(1);
  });
});
