import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button, Num } from "@/components/ui";
import { getNodeHealthReport } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { NodeHealthReport } from "@/types/vanta";
import { SettingsSection } from "./SettingsSection";
import { SettingsRow } from "./SettingsRow";

function formatOptionalMs(value: number | null, prefix = ""): string {
  return value != null ? `${prefix}${value} ms` : "—";
}

export function NodeHealthSection() {
  const { t } = useTranslation();
  const coreRunning = useAppStore((s) => s.coreRunning);
  const [report, setReport] = useState<NodeHealthReport | null>(null);
  const [loading, setLoading] = useState(false);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      const next = await getNodeHealthReport(24);
      if (next) setReport(next);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh, coreRunning]);

  const nodes = report?.nodes.slice(0, 12) ?? [];

  return (
    <SettingsSection
      label={t("settings.systemHealth.nodeHealth.section")}
      trailing={
        <Button size="xs" variant="ghost" disabled={loading} onClick={() => void refresh()}>
          {t("settings.systemHealth.nodeHealth.refresh")}
        </Button>
      }
    >
      {nodes.length === 0 ? (
        <SettingsRow title={t("settings.systemHealth.nodeHealth.empty")} />
      ) : (
        nodes.map((node) => (
          <SettingsRow
            key={`${node.group}-${node.node}`}
            title={node.node}
            description={`${node.group} · ${t("settings.systemHealth.nodeHealth.samples")} ${node.sampleCount} · ${t("settings.systemHealth.nodeHealth.failures")} ${node.consecutiveFailures}`}
          >
            <div className="flex shrink-0 items-center gap-3 text-caption text-fg-muted">
              <Num>{Math.round(node.successRate * 100)}%</Num>
              <Num>{formatOptionalMs(node.p95DelayMs)}</Num>
              <Num>{formatOptionalMs(node.jitterMs, "±")}</Num>
            </div>
          </SettingsRow>
        ))
      )}
    </SettingsSection>
  );
}
