import React from "react";
import { cn } from "@/lib/cn";

export function FormField({
  label,
  hint,
  error,
  htmlFor,
  className,
  children,
}: {
  label?: React.ReactNode;
  hint?: React.ReactNode;
  error?: React.ReactNode;
  htmlFor?: string;
  className?: string;
  children: React.ReactNode;
}) {
  return (
    <label htmlFor={htmlFor} className={cn("block space-y-1.5", className)}>
      {label && <span className="block text-xs font-medium text-fg-secondary">{label}</span>}
      {children}
      {hint && (
        <span className="block text-caption font-normal text-pretty text-fg-muted">{hint}</span>
      )}
      {error && <span className="block text-caption text-danger">{error}</span>}
    </label>
  );
}
