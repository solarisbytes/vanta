import { cn } from "@/lib/cn";
import { FOCUS_RING_CLASS } from "./interaction";

interface SwitchProps {
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
  disabled?: boolean;
  label?: string;
}

export function Switch({ checked, onCheckedChange, disabled, label }: SwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onCheckedChange(!checked)}
      className={cn(
        "relative inline-flex h-[20px] w-[36px] shrink-0 cursor-pointer items-center rounded-full transition-colors duration-150 disabled:cursor-not-allowed disabled:opacity-45",
        FOCUS_RING_CLASS,
        checked ? "bg-accent" : "bg-fg-muted/35"
      )}
    >
      <span
        className={cn(
          "pointer-events-none block h-[16px] w-[16px] rounded-full bg-white shadow-xs transition-transform duration-150",
          checked ? "translate-x-[18px]" : "translate-x-[2px]"
        )}
      />
    </button>
  );
}
