import type { ElementType, HTMLAttributes, ReactNode } from "react";
import { cn } from "@/lib/cn";
import { formatLatency, getLatencyColor } from "@/lib/format";

/** Elements that can host monospace numeric text. */
export type NumElement = "span" | "div" | "p" | "pre" | "code" | "kbd" | "dd" | "dt" | "ol" | "ul";

/**
 * Monospace, tabular numeric/machine text: latencies, speeds, byte sizes, ports,
 * IPs, timestamps, YAML/rule payloads. Use `as` when the content is block-level
 * (`pre`, `code`, `kbd`, `dd`, `ol`…) instead of adding `font-mono-num` by hand.
 */
export function Num({
  as: Component = "span",
  className,
  children,
  ...props
}: { as?: NumElement } & HTMLAttributes<HTMLElement>) {
  const Tag = Component as ElementType;
  return (
    <Tag className={cn("font-mono-num", className)} {...props}>
      {children}
    </Tag>
  );
}

/**
 * Latency readout with the shared tone thresholds: `<150ms` success,
 * `150–399ms` warning, `>=400ms` and timeouts (`0`) danger, unset muted.
 */
export function LatencyValue({
  delay,
  timeoutLabel,
  pendingLabel = null,
  fallback = null,
  className,
}: {
  delay: number | null | undefined;
  timeoutLabel: string;
  pendingLabel?: string | null;
  fallback?: ReactNode;
  className?: string;
}) {
  const label = formatLatency(delay, { timeout: timeoutLabel, pending: pendingLabel });
  if (!label) return <>{fallback}</>;
  return <Num className={cn("font-medium", getLatencyColor(delay), className)}>{label}</Num>;
}
