import React from "react";
import { cn } from "@/lib/cn";
import {
  BUTTON_PADDING,
  CONTROL_HEIGHT,
  CONTROL_TEXT,
  ICON_BUTTON_SIDE,
  type ControlSize,
} from "./controlSize";
import { DISABLED_CLASS, FOCUS_RING_CLASS } from "./interaction";

type ButtonVariant = "primary" | "secondary" | "ghost" | "danger" | "destructive";
type IconButtonSize = "icon-xs" | "icon" | "icon-md" | "icon-lg";

const ICON_BUTTON_TIER: Record<IconButtonSize, ControlSize> = {
  "icon-xs": "xs",
  icon: "sm",
  "icon-md": "md",
  "icon-lg": "lg",
};

const VARIANT_CLASS: Record<ButtonVariant, string> = {
  primary:
    "border border-transparent bg-primary text-primary-fg shadow-xs hover:bg-primary-hover hover:shadow-md",
  secondary:
    "border border-line-strong bg-subtle/60 text-fg hover:border-fg-muted/45 hover:bg-subtle hover:shadow-xs",
  ghost: "text-fg-secondary hover:bg-subtle hover:text-fg",
  danger: "bg-danger-soft text-danger hover:bg-danger-soft-hover",
  destructive:
    "border border-transparent bg-danger-solid text-white shadow-xs hover:bg-danger-solid-hover hover:shadow-md",
};

function sizeClass(size: ControlSize | IconButtonSize): string {
  if (size in ICON_BUTTON_TIER) {
    const tier = ICON_BUTTON_TIER[size as IconButtonSize];
    return cn(CONTROL_HEIGHT[tier], ICON_BUTTON_SIDE[tier], "p-0");
  }
  const tier = size as ControlSize;
  return cn(CONTROL_HEIGHT[tier], BUTTON_PADDING[tier], CONTROL_TEXT[tier]);
}

interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  /**
   * Fixed size scale (height / type shared with inputs and selects through `controlSize`):
   * - xs: 24px dense row controls
   * - sm: 28px compact controls
   * - md: 32px default (dialogs, footers, form rows)
   * - lg: 36px prominent controls
   * - icon-xs / icon / icon-md / icon-lg: square 24 / 28 / 32 / 36px icon buttons
   */
  size?: ControlSize | IconButtonSize;
}

export const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant = "secondary", size = "md", type = "button", ...props }, ref) => (
    <button
      ref={ref}
      type={type}
      className={cn(
        "inline-flex shrink-0 cursor-pointer items-center justify-center gap-1.5 whitespace-nowrap rounded-md font-medium transition-[color,background-color,border-color,box-shadow,transform,scale] duration-150 ease-out active:scale-[0.97] disabled:shadow-none select-none",
        FOCUS_RING_CLASS,
        DISABLED_CLASS,
        VARIANT_CLASS[variant],
        sizeClass(size),
        className
      )}
      {...props}
    />
  )
);
Button.displayName = "Button";
