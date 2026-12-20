import React from "react";
import { cn } from "@/lib/cn";
import { DISABLED_CLASS, FOCUS_RING_CLASS } from "./interaction";

export interface TextButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  tone?: "default" | "muted" | "accent";
  /** Render the label in the monospace numeric face (rule lines, addresses). */
  mono?: boolean;
}

/** Inline text-style action button with shared interaction/focus styling. */
export const TextButton = React.forwardRef<HTMLButtonElement, TextButtonProps>(
  ({ tone = "default", mono = false, className, type = "button", ...props }, ref) => (
    <button
      ref={ref}
      type={type}
      className={cn(
        "inline-flex cursor-pointer items-center rounded-sm bg-transparent text-left transition-colors",
        FOCUS_RING_CLASS,
        DISABLED_CLASS,
        mono && "font-mono-num",
        {
          "text-fg-secondary hover:text-fg": tone === "default",
          "text-fg-muted hover:text-fg": tone === "muted",
          "text-accent underline-offset-2 hover:underline": tone === "accent",
        },
        className
      )}
      {...props}
    />
  )
);
TextButton.displayName = "TextButton";
