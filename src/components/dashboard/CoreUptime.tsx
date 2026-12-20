import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { formatDateTime, formatUptime } from "@/lib/format";
import { useAppStore } from "@/stores/useAppStore";
import { Num } from "@/components/ui";

interface CoreUptimeValue {
  label: string;
  startedAt: number;
}

/**
 * Ticks locally against the backend-provided start timestamp, so uptime does
 * not depend on how long the webview has been mounted.
 */
function useCoreUptime(): CoreUptimeValue | null {
  const coreRunning = useAppStore((s) => s.coreRunning);
  const startedAt = useAppStore((s) => s.coreStartedAt);
  const [now, setNow] = useState(() => Date.now());
  const active = coreRunning && startedAt != null;

  useEffect(() => {
    if (!active) return;
    const tick = () => setNow(Date.now());
    tick();
    const timer = window.setInterval(tick, 1000);
    window.addEventListener("focus", tick);
    document.addEventListener("visibilitychange", tick);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", tick);
      document.removeEventListener("visibilitychange", tick);
    };
  }, [active, startedAt]);

  if (!active || startedAt == null) return null;
  return { label: formatUptime(now - startedAt), startedAt };
}

export function CoreUptime() {
  const { t } = useTranslation();
  const uptime = useCoreUptime();
  if (!uptime) return null;
  return (
    <Num
      title={t("dashboard.core.uptimeTooltip", {
        time: formatDateTime(uptime.startedAt),
      })}
    >
      {uptime.label}
    </Num>
  );
}
