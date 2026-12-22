import { Check } from "lucide-react";
import { cn } from "@/lib/cn";
import { DISABLED_CLASS, FOCUS_RING_CLASS } from "./interaction";
import { Icon } from "./Icon";

export function Checkbox({
  checked,
  onCheckedChange,
  disabled = false,
  label,
  children,
  className,
}: {
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
  disabled?: boolean;
  label?: string;
  children?: React.ReactNode;
  className?: string;
}) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onCheckedChange(!checked)}
      className={cn(
        "flex w-full cursor-pointer items-start gap-2 rounded text-left text-xs leading-relaxed text-fg-secondary",
        FOCUS_RING_CLASS,
        DISABLED_CLASS,
        className
      )}
    >
      <span
        className={cn(
          "mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded border transition-colors",
          checked
            ? "border-accent bg-accent text-white"
            : "border-line-strong bg-card text-transparent"
        )}
      >
        <Icon icon={Check} size="xs" />
      </span>
      {children && <span className="min-w-0 flex-1">{children}</span>}
    </button>
  );
}
