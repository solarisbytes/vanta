import React from "react";
import { cn } from "@/lib/cn";
import { CONTROL_MIN_WIDTH_CLASS, controlSizeClasses, type ControlSize } from "./controlSize";
import { FIELD_CLASS } from "./interaction";

export interface SelectProps extends Omit<React.SelectHTMLAttributes<HTMLSelectElement>, "size"> {
  size?: ControlSize;
  /** Render the selected value in the monospace numeric face. */
  mono?: boolean;
}

export const Select = React.forwardRef<HTMLSelectElement, SelectProps>(
  ({ className, size = "md", mono = false, ...props }, ref) => (
    <select
      ref={ref}
      className={cn(
        FIELD_CLASS,
        "w-full",
        CONTROL_MIN_WIDTH_CLASS,
        mono && "font-mono-num",
        controlSizeClasses[size],
        className
      )}
      {...props}
    />
  )
);
Select.displayName = "Select";
