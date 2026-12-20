import React from "react";
import { cn } from "@/lib/cn";
import { FOCUS_RING_INSET_CLASS } from "./interaction";

/** Row styling for grid-based (virtualized) lists: hairline divider, hover, list type scale. */
export const LIST_GRID_ROW_CLASS =
  "grid items-center border-b border-line text-xs transition-colors hover:bg-subtle/40";

/** Column-header bar for grid-based (virtualized) lists. */
export function ListHeaderRow({
  className,
  children,
  ...props
}: React.HTMLAttributes<HTMLDivElement>) {
  return (
    <div
      className={cn(
        "grid items-center border-b border-line bg-subtle/30 py-2 text-caption text-fg-muted",
        className
      )}
      {...props}
    >
      {children}
    </div>
  );
}

/** Full-bleed list surface with hairline top/bottom borders and row dividers. */
export function ListGroup({
  as: Component = "div",
  className,
  children,
}: {
  as?: "div" | "ul";
  className?: string;
  children: React.ReactNode;
}) {
  return (
    <Component className={cn("divide-y divide-line border-y border-line", className)}>
      {children}
    </Component>
  );
}

/** Shared list row geometry: 50px default, 44px dense, optional hover/selected states. */
export function ListRow({
  as: Component = "div",
  dense = false,
  hoverable = false,
  interactive = false,
  selected = false,
  className,
  children,
  type,
  ...rest
}: React.HTMLAttributes<HTMLElement> & {
  as?: "div" | "li" | "button";
  dense?: boolean;
  hoverable?: boolean;
  interactive?: boolean;
  selected?: boolean;
  type?: "button";
}) {
  const ComponentTag = Component as React.ElementType;
  return (
    <ComponentTag
      {...(Component === "button" ? { type: type ?? "button" } : {})}
      className={cn(
        "group relative flex w-full items-center justify-between text-left transition-colors duration-150",
        dense ? "min-h-[44px] gap-2 py-1.5 pr-1 pl-3" : "min-h-[50px] gap-4 px-3 py-2.5",
        (hoverable || interactive) && "hover:bg-subtle/40",
        interactive && cn("cursor-pointer", FOCUS_RING_INSET_CLASS),
        selected && "bg-accent-soft hover:bg-accent-soft",
        className
      )}
      {...rest}
    >
      {children}
    </ComponentTag>
  );
}

/** Full-row invisible click target for rows that also contain their own action buttons. */
export function RowOverlayButton({
  className,
  ...props
}: React.ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button
      type="button"
      className={cn(
        "absolute inset-0 cursor-pointer rounded-none",
        FOCUS_RING_INSET_CLASS,
        className
      )}
      {...props}
    />
  );
}
