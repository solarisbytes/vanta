import type { ReactNode } from "react";
import { cn } from "@/lib/cn";

/** Page-level filter/action row: filters on the left, secondary actions on the right. */
export function Toolbar({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div className={cn("flex flex-wrap items-center justify-between gap-x-2.5 gap-y-2", className)}>
      {children}
    </div>
  );
}

/** Groups controls inside a {@link Toolbar} or `PageHeader` actions slot. */
export function ToolbarGroup({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div className={cn("flex min-w-0 flex-wrap items-center gap-2", className)}>{children}</div>
  );
}
