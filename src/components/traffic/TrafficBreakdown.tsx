import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { cn } from "@/lib/cn";
import { formatBytes, formatPercent } from "@/lib/format";
import type { TrafficDimensionRow } from "@/types/vanta";
import { EmptyState, LIST_GRID_ROW_CLASS, ListHeaderRow, Num } from "@/components/ui";

const TOP_COUNT = 7;

function total(row: TrafficDimensionRow): number {
  return row.upload + row.download;
}

function buildRows(rows: TrafficDimensionRow[], otherLabel: string): TrafficDimensionRow[] {
  const sorted = rows
    .filter((row) => total(row) > 0)
    .slice()
    .sort((a, b) => total(b) - total(a) || a.key.localeCompare(b.key));
  if (sorted.length <= TOP_COUNT) return sorted;

  const rest = sorted.slice(TOP_COUNT);
  const other = rest.reduce<TrafficDimensionRow>(
    (sum, row) => ({
      ...sum,
      upload: sum.upload + row.upload,
      download: sum.download + row.download,
    }),
    { key: otherLabel, upload: 0, download: 0 }
  );
  return [...sorted.slice(0, TOP_COUNT), other];
}

const GRID_COLS = "grid-cols-[minmax(0,1fr)_76px_76px_84px_140px]";

export function TrafficBreakdown({
  rows,
  label,
  emptyText,
  rangeTotal,
}: {
  rows: TrafficDimensionRow[];
  label: string;
  emptyText: string;
  rangeTotal?: number;
}) {
  const { t } = useTranslation();
  const grouped = useMemo(() => buildRows(rows, t("traffic.breakdown.other")), [rows, t]);
  const attributed = useMemo(() => rows.reduce((sum, row) => sum + total(row), 0), [rows]);
  const unattributed =
    rangeTotal !== undefined && rangeTotal > attributed ? rangeTotal - attributed : 0;
  const shareBase = rangeTotal !== undefined && rangeTotal > attributed ? rangeTotal : attributed;

  if (grouped.length === 0 && unattributed === 0) {
    return <EmptyState className="border-t border-line">{emptyText}</EmptyState>;
  }

  return (
    <div className="border-t border-line">
      <ListHeaderRow className={cn("gap-3 px-3", GRID_COLS)}>
        <span>{label}</span>
        <span className="text-right">{t("traffic.breakdown.columns.upload")}</span>
        <span className="text-right">{t("traffic.breakdown.columns.download")}</span>
        <span className="text-right">{t("traffic.breakdown.columns.total")}</span>
        <span className="text-right">{t("traffic.breakdown.columns.share")}</span>
      </ListHeaderRow>
      {grouped.map((row, index) => {
        const rowTotal = total(row);
        const percent = shareBase > 0 ? (rowTotal / shareBase) * 100 : 0;
        return (
          <div
            key={`${row.key}-${index}`}
            className={cn(LIST_GRID_ROW_CLASS, "gap-3 px-3 py-2.5", GRID_COLS)}
          >
            <span className="min-w-0 truncate font-medium text-fg" title={row.key}>
              {row.key}
            </span>
            <Num className="text-right text-caption text-fg-secondary">
              {formatBytes(row.upload)}
            </Num>
            <Num className="text-right text-caption text-fg-secondary">
              {formatBytes(row.download)}
            </Num>
            <Num className="text-right font-medium text-fg tabular-nums">
              {formatBytes(rowTotal)}
            </Num>
            <span className="flex items-center justify-end gap-2">
              <Num className="w-11 text-right text-caption text-fg-secondary">
                {formatPercent(percent)}
              </Num>
              <span className="h-1 w-14 shrink-0 overflow-hidden rounded-full bg-progress-track">
                <span
                  className="block h-full rounded-full bg-accent"
                  style={{ width: `${Math.max(percent, percent > 0 ? 1 : 0)}%` }}
                />
              </span>
            </span>
          </div>
        );
      })}
      {unattributed > 0 && (
        <div
          className={cn(
            LIST_GRID_ROW_CLASS,
            "gap-3 bg-subtle/30 px-3 py-2 text-fg-muted",
            GRID_COLS
          )}
        >
          <span className="min-w-0 truncate text-caption">
            {t("traffic.breakdown.unattributed")}
          </span>
          <span className="text-right text-caption">—</span>
          <span className="text-right text-caption">—</span>
          <Num className="text-right text-caption tabular-nums">{formatBytes(unattributed)}</Num>
          <span className="flex items-center justify-end gap-2">
            <Num className="w-11 text-right text-caption">
              {formatPercent(shareBase > 0 ? (unattributed / shareBase) * 100 : 0)}
            </Num>
            <span className="h-1 w-14 shrink-0 overflow-hidden rounded-full bg-progress-track">
              <span
                className="block h-full rounded-full bg-fg-muted/40"
                style={{
                  width: `${Math.max(shareBase > 0 ? (unattributed / shareBase) * 100 : 0, 1)}%`,
                }}
              />
            </span>
          </span>
        </div>
      )}
    </div>
  );
}
