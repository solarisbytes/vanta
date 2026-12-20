import React from "react";
import { cn } from "@/lib/cn";
import { DISABLED_CLASS, FOCUS_RING_CLASS } from "./interaction";

export interface ToggleChipProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  active?: boolean;
}

/** Compact bordered toggle chip used for filters and multi-select lists. */
export const ToggleChip = React.forwardRef<HTMLButtonElement, ToggleChipProps>(
  ({ active = false, className, type = "button", ...props }, ref) => (
    <button
      ref={ref}
      type={type}
      className={cn(
        "cursor-pointer rounded border px-2 py-0.5 text-caption transition",
        FOCUS_RING_CLASS,
        DISABLED_CLASS,
        active
          ? "border-accent/60 bg-accent-soft text-accent"
          : "border-line bg-card text-fg-secondary hover:border-line-strong hover:text-fg",
        className
      )}
      aria-pressed={active}
      {...props}
    />
  )
);
ToggleChip.displayName = "ToggleChip";

export interface SelectableCardProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  active?: boolean;
}

/** Two-line selectable option card used in forms. */
export const SelectableCard = React.forwardRef<HTMLButtonElement, SelectableCardProps>(
  ({ active = false, className, type = "button", ...props }, ref) => (
    <button
      ref={ref}
      type={type}
      className={cn(
        "rounded-md border px-3 py-2 text-left transition",
        FOCUS_RING_CLASS,
        "disabled:cursor-not-allowed disabled:opacity-45",
        active ? "border-accent/60 bg-accent-soft" : "border-line hover:border-line-strong",
        className
      )}
      aria-pressed={active}
      {...props}
    />
  )
);
SelectableCard.displayName = "SelectableCard";
