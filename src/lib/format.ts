import i18n from "@/i18n";
import { localDateKey } from "@/lib/date";

export function createUniqueId(prefix: string): string {
  return `${prefix}-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
}

export function formatBytes(bytes: number, decimals = 1): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const unitBase = 1024;
  const sizes = ["B", "KB", "MB", "GB", "TB"];
  const unitIndex = Math.max(
    0,
    Math.min(Math.floor(Math.log(bytes) / Math.log(unitBase)), sizes.length - 1)
  );
  return `${(bytes / Math.pow(unitBase, unitIndex)).toFixed(unitIndex === 0 ? 0 : decimals)} ${sizes[unitIndex]}`;
}

export function formatSpeed(bytesPerSec: number): string {
  return `${formatBytes(bytesPerSec, 1)}/s`;
}

/** Formats a 0–100 percentage for compact tables: `<10^-decimals%` below the precision floor. */
export function formatPercent(percent: number, decimals = 1): string {
  const threshold = 10 ** -decimals;
  if (percent > 0 && percent < threshold) return `<${threshold.toFixed(decimals)}%`;
  return `${percent.toFixed(decimals)}%`;
}

/** Formats a latency as `123 ms`, the timeout label for `0`, or `pending` when untested. */
export function formatLatency(
  delay: number | null | undefined,
  labels: { timeout: string; pending?: string | null }
): string | null {
  if (delay === 0) return labels.timeout;
  if (delay && delay > 0) return `${delay} ms`;
  return labels.pending ?? null;
}

export function getLatencyColor(delay?: number | null): string {
  if (delay === undefined || delay === null) return "text-fg-muted";
  // 0 means the latency test timed out or failed — an actionable failure, not "unknown".
  if (delay <= 0) return "text-danger";
  if (delay < 150) return "text-success";
  if (delay < 400) return "text-warning";
  return "text-danger";
}

export function formatRelativeTime(timestamp: number): string {
  const diffSec = Math.max(0, Math.floor((Date.now() - timestamp) / 1000));
  if (diffSec < 60) return i18n.t("common.time.secondsAgo", { value: diffSec });
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return i18n.t("common.time.minutesAgo", { value: diffMin });
  const diffHour = Math.floor(diffMin / 60);
  if (diffHour < 24) return i18n.t("common.time.hoursAgo", { value: diffHour });
  return i18n.t("common.time.daysAgo", { value: Math.floor(diffHour / 24) });
}

/** Formats an elapsed duration as `HH:MM:SS`, prefixing days when needed. */
export function formatUptime(elapsedMs: number): string {
  const totalSeconds = Number.isFinite(elapsedMs) ? Math.max(0, Math.floor(elapsedMs / 1000)) : 0;
  const days = Math.floor(totalSeconds / 86400);
  const hours = Math.floor((totalSeconds % 86400) / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  const clock = [hours, minutes, seconds].map((value) => String(value).padStart(2, "0")).join(":");
  return days > 0 ? i18n.t("common.time.daysDuration", { days, clock }) : clock;
}

/** Formats a local time of day as `HH:MM:SS`, or `MM:SS` when `includeHours` is false. */
export function formatClockTime(date: Date, includeHours = true): string {
  const values = includeHours
    ? [date.getHours(), date.getMinutes(), date.getSeconds()]
    : [date.getMinutes(), date.getSeconds()];
  return values.map((value) => String(value).padStart(2, "0")).join(":");
}

export function formatDateTime(
  timestamp: number,
  style: "iso" | "short" | "locale" = "iso"
): string {
  const locale = i18n.resolvedLanguage ?? i18n.language;
  if (style === "short") {
    return new Date(timestamp).toLocaleString(locale, {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
    });
  }
  if (style === "locale") {
    return new Date(timestamp).toLocaleString(locale, { hour12: false });
  }
  const date = new Date(timestamp);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
}

export function splitFormattedValue(formatted: string): {
  value: string;
  unit: string;
} {
  const index = formatted.lastIndexOf(" ");
  if (index === -1) return { value: formatted, unit: "" };
  return {
    value: formatted.slice(0, index),
    unit: formatted.slice(index + 1),
  };
}

export function formatBytesParts(bytes: number, decimals = 1): { value: string; unit: string } {
  return splitFormattedValue(formatBytes(bytes, decimals));
}

export function formatCoreVersion(raw: string): string {
  const verMatch = raw.match(/v\d+\.\d+\.\d+(?:[-.\w]*)?/i);
  const archMatch = raw.match(/\b(arm64|amd64|x86_64|aarch64)\b/i);
  if (verMatch) {
    return archMatch ? `${verMatch[0]} (${archMatch[1]})` : verMatch[0];
  }
  return raw.trim() || "—";
}

export function formatExpireDate(timestamp: number): string {
  return localDateKey(new Date(timestamp));
}

export function extractHostname(url?: string): string {
  if (!url) return "";
  try {
    return new URL(url).hostname;
  } catch {
    return url;
  }
}
