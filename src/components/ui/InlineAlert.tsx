import React from "react";
import { AlertCircle, AlertTriangle, Info, type LucideIcon } from "lucide-react";
import { cn } from "@/lib/cn";
import { Icon } from "./Icon";

type AlertVariant = "error" | "warning" | "info";

const ALERT_ICON: Record<AlertVariant, LucideIcon> = {
  error: AlertCircle,
  warning: AlertTriangle,
  info: Info,
};

const ALERT_TONE: Record<AlertVariant, string> = {
  error: "border-danger/25 bg-danger-soft text-danger",
  warning: "border-warning/25 bg-warning-soft text-warning",
  info: "border-line bg-subtle/30 text-fg-muted",
};

export function InlineAlert({
  variant = "error",
  icon = true,
  action,
  className,
  children,
  ...props
}: React.HTMLAttributes<HTMLDivElement> & {
  variant?: AlertVariant;
  icon?: boolean;
  action?: React.ReactNode;
}) {
  return (
    <div
      role={variant === "error" ? "alert" : props.role}
      className={cn(
        "flex items-start gap-2 rounded-md border px-3 py-2 text-xs",
        ALERT_TONE[variant],
        className
      )}
      {...props}
    >
      {icon && <Icon icon={ALERT_ICON[variant]} className="mt-0.5" />}
      <div className="min-w-0 flex-1 whitespace-pre-wrap break-words">{children}</div>
      {action}
    </div>
  );
}
