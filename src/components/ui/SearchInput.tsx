import { Search } from "lucide-react";
import { cn } from "@/lib/cn";
import { Icon } from "./Icon";
import { Input } from "./Input";
import type { ControlSize } from "./controlSize";

export function SearchInput({
  value,
  onChange,
  placeholder,
  ariaLabel,
  className,
  inputClassName,
  size = "md",
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  ariaLabel: string;
  className?: string;
  inputClassName?: string;
  size?: ControlSize;
}) {
  return (
    <div className={cn("relative", className)}>
      <Icon
        icon={Search}
        className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-fg-muted"
      />
      <Input
        value={value}
        aria-label={ariaLabel}
        onChange={(event) => onChange(event.target.value)}
        placeholder={placeholder}
        size={size}
        className={cn("pl-8", inputClassName)}
      />
    </div>
  );
}
