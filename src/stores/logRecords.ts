import type { LogEntry, LogRecord } from "@/types/vanta";

export function logEntryFromRecord(record: LogRecord, index: number): LogEntry {
  return {
    id: `stored-${index}-${record.timestamp}-${record.source}`,
    timestamp: record.timestamp.slice(11, 19) || record.timestamp,
    level: record.level,
    payload: record.message,
  };
}

export function logDeduplicationKey(entry: Pick<LogEntry, "timestamp" | "payload">): string {
  return `${entry.timestamp}\u0000${entry.payload}`;
}
