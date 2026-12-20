import type { ReactNode } from "react";
import { cn } from "@/lib/cn";
import { SectionLabel } from "./SectionLabel";

/**
 * Drawer/inspector section: optional heading with a count badge, optional
 * caption, then the section body. Stacks with `space-y-6` inside `RightDrawer`.
 */
export function DrawerSection({
  title,
  badge,
  description,
  children,
  className,
}: {
  title?: ReactNode;
  badge?: ReactNode;
  description?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={cn("space-y-2", className)}>
      {title || badge ? (
        <div className="flex items-center gap-2">
          {title ? <SectionLabel>{title}</SectionLabel> : null}
          {badge}
        </div>
      ) : null}
      {description ? <p className="text-caption text-fg-muted">{description}</p> : null}
      {children}
    </section>
  );
}

/** Vertical stack wrapper for drawer sections (single source for section gaps). */
export function DrawerSections({
  children,
  className,
}: {
  children: ReactNode;
  className?: string;
}) {
  return <div className={cn("space-y-6", className)}>{children}</div>;
}
