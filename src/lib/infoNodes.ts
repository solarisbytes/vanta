/**
 * Subscription "info nodes" carry traffic/expiry text instead of a real server
 * (e.g. `剩余流量：100G`, `套餐到期：2025-01-01`, `剩余 143.07 GB · 01-01 发放新流量`).
 * Kept identical to Rust `INFO_NODE_EXCLUDE_FILTER` while avoiding false positives
 * on real nodes containing `流量倍率:0.7`, etc.
 */
export const INFO_NODE_EXCLUDE_FILTER =
  "(?i)(剩余|到期|过期|官网|套餐|重置|已用流量|可用流量|总流量|流量统计|流量不足|流量用尽|发放新流量|流量\\s*(?:[:：]|\\d)|expire|website|official|traffic\\s*(?:left|remain|reset|used|limit|stat|[:：]|\\d)|(?:left|remain(?:ing)?|used|total)\\s*traffic)";

export const INFO_NODE_PATTERN = new RegExp(INFO_NODE_EXCLUDE_FILTER.replace(/^\(\?i\)/, ""), "i");

export function isInfoNode(name: string): boolean {
  return INFO_NODE_PATTERN.test(name);
}
