import { useEffect, useMemo, useRef, useState } from "react";
import { Download, Pause, Play } from "lucide-react";
import { useTranslation } from "react-i18next";
import { LogDetailDrawer } from "@/components/logs/LogDetailDrawer";
import {
  Button,
  EmptyState,
  Icon,
  Num,
  PageContainer,
  PageHeader,
  RowOverlayButton,
  SearchInput,
  SegmentedControl,
  Toolbar,
  VirtualList,
} from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { showErrorToast } from "@/lib/toast";
import { cn } from "@/lib/cn";
import { exportLogs } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { LogEntry, LogLevel } from "@/types/vanta";

const LEVELS: Array<LogLevel | "all"> = ["all", "debug", "info", "warning", "error"];

function levelClass(level: LogLevel): string {
  if (level === "error") return "text-danger";
  if (level === "warning") return "text-warning";
  if (level === "debug") return "text-fg-muted/60";
  return "text-fg-muted";
}

export function LogsPage() {
  const { t } = useTranslation();
  const logs = useAppStore((s) => s.logs);
  const logsPaused = useAppStore((s) => s.logsPaused);
  const toggleLogsPaused = useAppStore((s) => s.toggleLogsPaused);
  const pushToast = useAppStore((s) => s.pushToast);
  const logRetentionDays = useAppStore((s) => s.logRetentionDays);

  const [level, setLevel] = useState<LogLevel | "all">("all");
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<LogEntry | null>(null);
  const { pending: exporting, run } = useAsyncAction();
  const exportUrlRef = useRef<string | null>(null);

  useEffect(() => {
    return () => {
      if (exportUrlRef.current) {
        URL.revokeObjectURL(exportUrlRef.current);
        exportUrlRef.current = null;
      }
    };
  }, []);

  const filtered = useMemo(() => {
    const normalizedQuery = query.trim().toLowerCase();
    return logs.filter((entry) => {
      if (level !== "all" && entry.level !== level) return false;
      if (normalizedQuery && !entry.payload.toLowerCase().includes(normalizedQuery)) return false;
      return true;
    });
  }, [logs, level, query]);

  const handleExport = () =>
    run(async () => {
      try {
        const exported = await exportLogs();
        const now = new Date();
        const fallbackName = `vanta-logs-${now.getFullYear()}${String(now.getMonth() + 1).padStart(2, "0")}${String(now.getDate()).padStart(2, "0")}-${String(now.getHours()).padStart(2, "0")}${String(now.getMinutes()).padStart(2, "0")}${String(now.getSeconds()).padStart(2, "0")}.log`;
        const ordered = logs.slice().reverse();
        const fallbackContent = ordered
          .map(
            (entry) => `${entry.timestamp} [${entry.level.toUpperCase()}] [mihomo] ${entry.payload}`
          )
          .join("\n");
        const payload = exported ?? {
          filename: fallbackName,
          content: fallbackContent ? `${fallbackContent}\n` : "",
          count: ordered.length,
        };

        if (!payload.content || payload.count === 0) {
          pushToast({ title: t("logs.toast.nothingToExport") });
          return;
        }

        const blob = new Blob([payload.content], {
          type: "text/plain;charset=utf-8",
        });
        if (exportUrlRef.current) URL.revokeObjectURL(exportUrlRef.current);
        const url = URL.createObjectURL(blob);
        exportUrlRef.current = url;
        const anchor = document.createElement("a");
        anchor.href = url;
        anchor.download = payload.filename;
        anchor.style.display = "none";
        document.body.appendChild(anchor);
        anchor.click();
        anchor.remove();
        window.setTimeout(() => {
          if (exportUrlRef.current === url) exportUrlRef.current = null;
          URL.revokeObjectURL(url);
        }, 30_000);
        pushToast({
          title: t("logs.toast.exported"),
          description: t("logs.toast.exportedDescription", {
            filename: payload.filename,
            count: payload.count,
          }),
          variant: "success",
        });
      } catch (err) {
        showErrorToast(pushToast, t("logs.toast.exportFailed"), err);
      }
    });

  return (
    <PageContainer className="flex h-full flex-col space-y-3.5">
      <PageHeader
        title={t("logs.pageTitle")}
        actions={
          <>
            <Button
              size="sm"
              variant="ghost"
              disabled={logs.length === 0 || exporting}
              title={t("logs.actions.exportTooltip", { days: logRetentionDays })}
              onClick={() => void handleExport()}
            >
              <Icon icon={Download} />
              {exporting ? t("logs.actions.exporting") : t("logs.actions.export")}
            </Button>
            <Button size="sm" variant="ghost" onClick={toggleLogsPaused}>
              {logsPaused ? <Icon icon={Play} /> : <Icon icon={Pause} />}
              {logsPaused ? t("logs.actions.resume") : t("logs.actions.pause")}
            </Button>
          </>
        }
      />

      <Toolbar>
        <SearchInput
          value={query}
          onChange={setQuery}
          ariaLabel={t("logs.filterAria")}
          placeholder={t("logs.filterPlaceholder")}
          className="min-w-[220px] max-w-xs flex-1"
        />

        <SegmentedControl
          value={level}
          ariaLabel={t("logs.levelAria")}
          options={LEVELS.map((lv) => ({ id: lv, label: lv.toUpperCase() }))}
          onChange={setLevel}
        />
      </Toolbar>

      <div className="flex min-h-0 flex-1 flex-col border-t border-line">
        <VirtualList
          items={filtered}
          estimateSize={24}
          overscan={15}
          className="min-h-0 flex-1 overflow-y-auto py-1 text-caption"
          rowClassName="flex items-center px-3 hover:bg-subtle/40"
          empty={<EmptyState className="py-16 font-sans">{t("logs.empty")}</EmptyState>}
          renderItem={(entry) => (
            <>
              <RowOverlayButton
                className="z-10"
                aria-label={t("logs.viewDetailAria", { time: entry.timestamp })}
                onClick={() => setSelected(entry)}
              />
              <Num className="pointer-events-none flex min-w-0 flex-1 items-center gap-3">
                <span className="w-[72px] shrink-0 text-fg-muted">{entry.timestamp}</span>
                <span className={cn("w-14 shrink-0 uppercase", levelClass(entry.level))}>
                  {entry.level}
                </span>
                <span className="truncate text-fg-secondary" title={entry.payload}>
                  {entry.payload}
                </span>
              </Num>
            </>
          )}
        />
      </div>

      <LogDetailDrawer entry={selected} onClose={() => setSelected(null)} />
    </PageContainer>
  );
}
