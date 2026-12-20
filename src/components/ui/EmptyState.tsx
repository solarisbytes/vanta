import type { ReactNode } from "react";
import type { LucideIcon } from "lucide-react";
import { cn } from "@/lib/cn";
import { Icon } from "./Icon";

/**
 * Centered "nothing here" placeholder for lists, panels and full pages.
 * Pass `action` for a follow-up control (e.g. "add profile").
 */
export function EmptyState({
  icon,
  children,
  action,
  className,
}: {
  icon?: LucideIcon;
  children: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cn(
        "flex flex-col items-center justify-center gap-3 py-12 text-center text-xs text-fg-muted",
        className
      )}
    >
      {icon ? <Icon icon={icon} size="xl" className="text-fg-muted/60" /> : null}
      <div>{children}</div>
      {action}
    </div>
  );
}
