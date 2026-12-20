import React from "react";
import { cn } from "@/lib/cn";
import { FOCUS_RING_CLASS } from "./interaction";

/**
 * Unstyled native button for bespoke chrome (sidebar navigation, chart hit
 * areas). Provides `type="button"` and the shared focus ring; every other
 * class comes from the caller. Prefer `Button`, `TextButton` or
 * `RowOverlayButton` whenever a standard control fits.
 */
export const UnstyledButton = React.forwardRef<
  HTMLButtonElement,
  React.ButtonHTMLAttributes<HTMLButtonElement>
>(({ className, type = "button", ...props }, ref) => (
  <button ref={ref} type={type} className={cn(FOCUS_RING_CLASS, className)} {...props} />
));
UnstyledButton.displayName = "UnstyledButton";
