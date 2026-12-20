import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";

export type ChartHoverMapping = "bucket" | "nearest" | "none";

interface UseChartHoverOptions {
  /** Total number of slots/points rendered by the chart. */
  count: number;
  /** Only indices below this are interactive (e.g. observed buckets). Defaults to count. */
  limit?: number;
  /**
   * How pointer x maps to a sample: "bucket" treats the chart as `count` equal
   * columns, "nearest" picks the closest point on an edge-to-edge series,
   * "none" disables pointer tracking (hover only via the hit buttons).
   */
  mapping?: ChartHoverMapping;
  /** Changing this clears the active sample (e.g. a new day or range was loaded). */
  resetKey?: string | number;
}

/**
 * Shared hover state for charts: pointer tracking, keyboard navigation with a
 * roving tabindex, and per-point hit props. Only one hit area is in the tab
 * order at a time; arrow keys / Home / End move between samples.
 */
export function useChartHover({
  count,
  limit = count,
  mapping = "bucket",
  resetKey,
}: UseChartHoverOptions) {
  const [activeIndex, setActiveIndex] = useState<number | null>(null);
  const buttonsRef = useRef<Array<HTMLButtonElement | null>>([]);
  const interactiveCount = Math.max(0, Math.min(limit, count));
  const active =
    activeIndex != null && activeIndex >= 0 && activeIndex < interactiveCount ? activeIndex : null;

  // Drop stale selections when the underlying resetKey changes (growing sample
  // count clamps `active` above instead of clearing hover every tick).
  useEffect(() => {
    setActiveIndex(null);
  }, [resetKey]);

  const focusSample = (index: number) => {
    if (interactiveCount === 0) return;
    const next = Math.max(0, Math.min(interactiveCount - 1, index));
    setActiveIndex(next);
    buttonsRef.current[next]?.focus();
  };

  const onMouseMove = (event: MouseEvent<HTMLElement>) => {
    if (mapping === "none" || interactiveCount === 0) return;
    const rect = event.currentTarget.getBoundingClientRect();
    if (rect.width <= 0) return;
    const ratio = (event.clientX - rect.left) / rect.width;
    const index =
      mapping === "nearest"
        ? Math.round(ratio * (interactiveCount - 1))
        : Math.floor(ratio * count);
    setActiveIndex(index >= 0 && index < interactiveCount ? index : null);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (interactiveCount === 0) return;
    const current = active ?? 0;
    let next: number;
    if (event.key === "ArrowLeft") next = current - 1;
    else if (event.key === "ArrowRight") next = current + 1;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = interactiveCount - 1;
    else return;
    event.preventDefault();
    focusSample(next);
  };

  const hitProps = (index: number) => ({
    ref: (element: HTMLButtonElement | null) => {
      buttonsRef.current[index] = element;
    },
    tabIndex: index === (active ?? 0) ? 0 : -1,
    onMouseEnter: () => setActiveIndex(index),
    onFocus: () => setActiveIndex(index),
    onBlur: () => setActiveIndex((current) => (current === index ? null : current)),
    onClick: () => setActiveIndex(index),
  });

  return {
    activeIndex: active,
    setActiveIndex,
    containerProps: {
      onMouseLeave: () => setActiveIndex(null),
      onMouseMove,
      onKeyDown,
    },
    hitProps,
  };
}
