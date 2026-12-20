import React from "react";
import { cn } from "@/lib/cn";

interface BadgeProps extends React.HTMLAttributes<HTMLSpanElement> {
  variant?: "neutral" | "accent" | "success" | "warning" | "danger";
  /** Render contents in the monospace numeric face (counts, rule types, tokens). */
  mono?: boolean;
}

export function Badge({ className, variant = "neutral", mono = false, ...props }: BadgeProps) {
  return (
    <span
      className={cn(
        "inline-flex items-center rounded px-1.5 py-0.5 text-caption font-medium leading-tight whitespace-nowrap",
        mono && "font-mono-num",
        {
          "bg-subtle text-fg-secondary": variant === "neutral",
          "bg-accent-soft text-accent": variant === "accent",
          "bg-success-soft text-success": variant === "success",
          "bg-warning-soft text-warning": variant === "warning",
          "bg-danger-soft text-danger": variant === "danger",
        },
        className
      )}
      {...props}
    />
  );
}
