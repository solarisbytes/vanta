import i18n from "@/i18n";
import type { ProxyMode } from "@/types/vanta";

export const PROXY_MODE_OPTIONS: Array<{ id: ProxyMode; label: string }> = [
  {
    id: "rule",
    get label() {
      return proxyModeLabel("rule");
    },
  },
  {
    id: "global",
    get label() {
      return proxyModeLabel("global");
    },
  },
  {
    id: "direct",
    get label() {
      return proxyModeLabel("direct");
    },
  },
];

export function proxyModeLabel(mode: ProxyMode): string {
  if (mode === "rule") return i18n.t("proxyModes.rule");
  if (mode === "global") return i18n.t("proxyModes.global");
  return i18n.t("proxyModes.direct");
}
