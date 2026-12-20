import type { ReactNode } from "react";
import type React from "react";
import type { LucideIcon } from "lucide-react";
import { cn } from "@/lib/cn";
import { Icon } from "./Icon";
import { DISABLED_CLASS, FOCUS_RING_CLASS } from "./interaction";

export function MenuItemButton({
  icon: IconGlyph,
  label,
  danger = false,
  className,
  onClick,
  disabled,
  ...props
}: Omit<React.ButtonHTMLAttributes<HTMLButtonElement>, "children"> & {
  icon?: LucideIcon;
  label: ReactNode;
  danger?: boolean;
}) {
  return (
    <button
      {...props}
      type="button"
      role="menuitem"
      disabled={disabled}
      onClick={onClick}
      className={cn(
        "flex w-full cursor-pointer items-center gap-2 rounded px-2 py-1.5 text-left text-xs transition-colors",
        FOCUS_RING_CLASS,
        DISABLED_CLASS,
        danger
          ? "text-danger hover:bg-danger-soft"
          : "text-fg-secondary hover:bg-subtle hover:text-fg",
        className
      )}
    >
      {IconGlyph ? <Icon icon={IconGlyph} /> : null}
      {label}
    </button>
  );
}
