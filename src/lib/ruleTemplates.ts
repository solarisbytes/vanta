import { createRuleId } from "@/lib/policyDraft";
import { normalizeRuleConditionKey } from "@/lib/policyTemplates";
import type { Rule, TargetRef } from "@/types/vanta";

export type RuleTemplateId =
  | "domestic-direct"
  | "cn-finance-direct"
  | "apple-cn-direct"
  | "ai-proxy"
  | "streaming-proxy"
  | "lan-direct";

export interface RuleTemplateEntry {
  condition: string;
  modifiers?: readonly string[];
}

export interface RuleTemplateSpec {
  id: RuleTemplateId;
  nameKey: string;
  descriptionKey: string;
  category: "direct" | "proxy";
  defaultTarget: TargetRef;
  entries: readonly RuleTemplateEntry[];
}

function domainSuffixEntries(domains: readonly string[]): readonly RuleTemplateEntry[] {
  return domains.map((domain) => ({ condition: `DOMAIN-SUFFIX,${domain}` }));
}

const DIRECT_TARGET: TargetRef = { kind: "builtin", name: "DIRECT" };
const MAIN_GROUP_TARGET: TargetRef = { kind: "mainGroup" };

export const RULE_TEMPLATE_BY_ID: Readonly<Record<RuleTemplateId, RuleTemplateSpec>> = {
  "domestic-direct": {
    id: "domestic-direct",
    nameKey: "rules.templates.items.domestic-direct.name",
    descriptionKey: "rules.templates.items.domestic-direct.description",
    category: "direct",
    defaultTarget: DIRECT_TARGET,
    entries: domainSuffixEntries([
      "jd.com",
      "taobao.com",
      "tmall.com",
      "alipay.com",
      "meituan.com",
      "dianping.com",
      "pinduoduo.com",
      "bilibili.com",
      "baidu.com",
      "qq.com",
      "wechat.com",
      "12306.cn",
      "weibo.com",
      "zhihu.com",
      "douyin.com",
      "xiaohongshu.com",
    ]),
  },
  "cn-finance-direct": {
    id: "cn-finance-direct",
    nameKey: "rules.templates.items.cn-finance-direct.name",
    descriptionKey: "rules.templates.items.cn-finance-direct.description",
    category: "direct",
    defaultTarget: DIRECT_TARGET,
    entries: domainSuffixEntries([
      "icbc.com.cn",
      "ccb.com",
      "abchina.com",
      "boc.cn",
      "cmbchina.com",
      "bankcomm.com",
      "psbc.com",
      "unionpay.com",
      "95516.com",
    ]),
  },
  "apple-cn-direct": {
    id: "apple-cn-direct",
    nameKey: "rules.templates.items.apple-cn-direct.name",
    descriptionKey: "rules.templates.items.apple-cn-direct.description",
    category: "direct",
    defaultTarget: DIRECT_TARGET,
    entries: domainSuffixEntries([
      "aaplimg.com",
      "cdn-apple.com",
      "mzstatic.com",
      "apple-cloudkit.com",
      "icloud-content.com",
    ]),
  },
  "ai-proxy": {
    id: "ai-proxy",
    nameKey: "rules.templates.items.ai-proxy.name",
    descriptionKey: "rules.templates.items.ai-proxy.description",
    category: "proxy",
    defaultTarget: MAIN_GROUP_TARGET,
    entries: domainSuffixEntries([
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
    ]),
  },
  "streaming-proxy": {
    id: "streaming-proxy",
    nameKey: "rules.templates.items.streaming-proxy.name",
    descriptionKey: "rules.templates.items.streaming-proxy.description",
    category: "proxy",
    defaultTarget: MAIN_GROUP_TARGET,
    entries: domainSuffixEntries([
      "netflix.com",
      "nflxvideo.net",
      "disneyplus.com",
      "youtube.com",
      "googlevideo.com",
      "spotify.com",
      "hbo.com",
      "twitch.tv",
    ]),
  },
  "lan-direct": {
    id: "lan-direct",
    nameKey: "rules.templates.items.lan-direct.name",
    descriptionKey: "rules.templates.items.lan-direct.description",
    category: "direct",
    defaultTarget: DIRECT_TARGET,
    entries: [
      { condition: "DOMAIN-SUFFIX,local" },
      { condition: "DOMAIN-SUFFIX,lan" },
      { condition: "IP-CIDR,192.168.0.0/16", modifiers: ["no-resolve"] },
      { condition: "IP-CIDR,10.0.0.0/8", modifiers: ["no-resolve"] },
      { condition: "IP-CIDR,172.16.0.0/12", modifiers: ["no-resolve"] },
      { condition: "IP-CIDR,100.64.0.0/10", modifiers: ["no-resolve"] },
    ],
  },
};

export const RULE_TEMPLATES: readonly RuleTemplateSpec[] = [
  RULE_TEMPLATE_BY_ID["domestic-direct"],
  RULE_TEMPLATE_BY_ID["cn-finance-direct"],
  RULE_TEMPLATE_BY_ID["apple-cn-direct"],
  RULE_TEMPLATE_BY_ID["ai-proxy"],
  RULE_TEMPLATE_BY_ID["streaming-proxy"],
  RULE_TEMPLATE_BY_ID["lan-direct"],
];

/** Plan adding a built-in rule template while deduplicating against enabled existing rules. */
export function planRuleTemplateApplication(
  templateId: RuleTemplateId,
  existingRules: readonly Rule[],
  targetOverride?: TargetRef
): { rulesToAdd: Rule[]; skippedCount: number; totalCount: number } {
  const spec = RULE_TEMPLATE_BY_ID[templateId];
  const target = targetOverride ?? spec.defaultTarget;
  const seen = new Set<string>();

  for (const rule of existingRules) {
    if (!rule.enabled) continue;
    seen.add(normalizeRuleConditionKey(rule.condition));
  }

  const rulesToAdd: Rule[] = [];
  let skippedCount = 0;

  for (const entry of spec.entries) {
    const key = normalizeRuleConditionKey(entry.condition);
    if (seen.has(key)) {
      skippedCount += 1;
      continue;
    }
    seen.add(key);
    rulesToAdd.push({
      id: createRuleId(),
      condition: entry.condition,
      target: { ...target },
      modifiers: entry.modifiers ? [...entry.modifiers] : [],
      enabled: true,
    });
  }

  return {
    rulesToAdd,
    skippedCount,
    totalCount: spec.entries.length,
  };
}
