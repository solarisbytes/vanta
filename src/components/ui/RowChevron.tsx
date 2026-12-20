import { ChevronRight } from "lucide-react";
import { cn } from "@/lib/cn";
import { iconClass } from "./Icon";

/** Right-pointing chevron affordance for clickable rows and links. */
export function RowChevron({ className }: { className?: string }) {
  return (
    <ChevronRight
      aria-hidden="true"
      className={cn(
        iconClass("sm", "text-fg-muted transition-transform group-hover:translate-x-0.5"),
        className
      )}
    />
  );
}
