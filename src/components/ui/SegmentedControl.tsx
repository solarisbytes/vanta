import React from "react";
import type { LucideIcon } from "lucide-react";
import { cn } from "@/lib/cn";
import { Icon } from "./Icon";
import { FOCUS_RING_CLASS } from "./interaction";

type SegmentedControlOption<T extends string> = {
  id: T;
  label: string;
  icon?: LucideIcon;
};

export function SegmentedControl<T extends string>({
  value,
  options,
  onChange,
  className,
  ariaLabel,
  disabled,
}: {
  value: T;
  options: Array<SegmentedControlOption<T>>;
  onChange: (next: T) => void;
  className?: string;
  ariaLabel: string;
  disabled?: boolean;
}) {
  const optionRefs = React.useRef<Array<HTMLButtonElement | null>>([]);
  const activeIndex = options.findIndex((opt) => opt.id === value);
  const optionCount = options.length;
  // Roving tabindex: the checked radio is the group's single tab stop.
  const tabStopIndex = activeIndex >= 0 ? activeIndex : 0;

  const moveSelection = (nextIndex: number) => {
    const next = options[nextIndex];
    if (!next) return;
    optionRefs.current[nextIndex]?.focus();
    if (!disabled && next.id !== value) onChange(next.id);
  };

  const handleKeyDown = (event: React.KeyboardEvent<HTMLButtonElement>, index: number) => {
    if (optionCount === 0) return;

    let nextIndex: number;
    switch (event.key) {
      case "ArrowRight":
      case "ArrowDown":
        nextIndex = (index + 1) % optionCount;
        break;
      case "ArrowLeft":
      case "ArrowUp":
        nextIndex = (index - 1 + optionCount) % optionCount;
        break;
      case "Home":
        nextIndex = 0;
        break;
      case "End":
        nextIndex = optionCount - 1;
        break;
      default:
        return;
    }

    event.preventDefault();
    moveSelection(nextIndex);
  };

  return (
    <div
      role="radiogroup"
      aria-label={ariaLabel}
      className={cn(
        // Equal-width columns: the thumb can then travel with a pure
        // translateX instead of measuring buttons and animating layout.
        "relative inline-grid shrink-0 grid-flow-col rounded-md border border-line bg-subtle/85 p-0.5",
        disabled && "opacity-45",
        className
      )}
      aria-disabled={disabled || undefined}
      style={
        optionCount > 0
          ? { gridTemplateColumns: `repeat(${optionCount}, minmax(0, 1fr))` }
          : undefined
      }
    >
      {activeIndex >= 0 && (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute inset-y-0.5 left-0.5 rounded-[4px] bg-segment-thumb shadow-[var(--segment-thumb-shadow)] ring-1 ring-segment-thumb-ring transition-transform duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none"
          style={{
            width: `calc((100% - 0.25rem) / ${optionCount})`,
            transform: `translate3d(${activeIndex * 100}%, 0, 0)`,
          }}
        />
      )}
      {options.map((opt, index) => {
        const active = value === opt.id;
        const OptionIcon = opt.icon;
        let tabIndex = -1;
        if (!disabled && index === tabStopIndex) tabIndex = 0;
        return (
          <button
            key={opt.id}
            ref={(node) => {
              optionRefs.current[index] = node;
            }}
            type="button"
            role="radio"
            aria-checked={active}
            disabled={disabled}
            tabIndex={tabIndex}
            onClick={() => {
              if (!disabled) onChange(opt.id);
            }}
            onKeyDown={(event) => handleKeyDown(event, index)}
            className={cn(
              "relative z-10 flex cursor-pointer items-center justify-center gap-1.5 rounded-[4px] px-2.5 py-1 text-xs font-medium whitespace-nowrap transition-colors duration-150 select-none disabled:cursor-not-allowed",
              FOCUS_RING_CLASS,
              active ? "text-fg" : "text-fg-secondary hover:bg-fg/5 hover:text-fg"
            )}
          >
            {OptionIcon && <Icon icon={OptionIcon} />}
            {opt.label}
          </button>
        );
      })}
    </div>
  );
}
