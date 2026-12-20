import React from "react";
import { cn } from "@/lib/cn";
import { FIELD_CLASS } from "./interaction";

export interface TextareaProps extends React.TextareaHTMLAttributes<HTMLTextAreaElement> {
  /** Render the value in the monospace numeric face (YAML, headers, payloads). */
  mono?: boolean;
}

export const Textarea = React.forwardRef<HTMLTextAreaElement, TextareaProps>(
  ({ className, mono = false, ...props }, ref) => (
    <textarea
      ref={ref}
      className={cn(FIELD_CLASS, "w-full p-2.5 text-xs", mono && "font-mono-num", className)}
      {...props}
    />
  )
);
Textarea.displayName = "Textarea";
