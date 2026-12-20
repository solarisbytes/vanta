import type { ComponentProps } from "react";
import type { LucideIcon } from "lucide-react";
import { cn } from "@/lib/cn";

/** Icon size tiers: 12 / 14 / 16 / 20 / 28px (xl is reserved for empty states). */
export type IconSize = "xs" | "sm" | "md" | "lg" | "xl";

export const ICON_SIZE_CLASS: Record<IconSize, string> = {
  xs: "h-3 w-3",
  sm: "h-3.5 w-3.5",
  md: "h-4 w-4",
  lg: "h-5 w-5",
  xl: "h-7 w-7",
};

/** Size classes for icons that cannot use {@link Icon} (e.g. polymorphic icon props). */
export function iconClass(size: IconSize = "sm", className?: string): string {
  return cn(ICON_SIZE_CLASS[size], "shrink-0", className);
}

type IconProps = { icon: LucideIcon; size?: IconSize; className?: string } & Omit<
  ComponentProps<LucideIcon>,
  "ref" | "className"
>;

/**
 * Renders a lucide icon at the shared size scale.
 * Icons are decorative by default; pass `aria-hidden={false}` only when the
 * icon carries meaning that the surrounding label does not.
 */
export function Icon({
  icon: Glyph,
  size = "sm",
  className,
  "aria-hidden": ariaHidden = true,
  ...props
}: IconProps) {
  return <Glyph aria-hidden={ariaHidden} className={iconClass(size, className)} {...props} />;
}
