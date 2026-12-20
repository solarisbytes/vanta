import React from "react";
import { cn } from "@/lib/cn";

export function SectionLabel({
  as: Component = "h2",
  className,
  children,
}: {
  as?: "h2" | "h3" | "h4" | "span";
  className?: string;
  children: React.ReactNode;
}) {
  return (
    <Component className={cn("text-caption font-medium tracking-wide text-fg-muted", className)}>
      {children}
    </Component>
  );
}
