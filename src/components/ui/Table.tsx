import React from "react";
import { cn } from "@/lib/cn";

/** Scrollable, fixed-layout data table shell. */
export function Table({
  className,
  children,
  ...props
}: React.TableHTMLAttributes<HTMLTableElement>) {
  return (
    <div className="overflow-x-auto">
      <table
        className={cn("w-full table-fixed border-collapse text-caption", className)}
        {...props}
      >
        {children}
      </table>
    </div>
  );
}

export function TableHeaderCell({
  className,
  ...props
}: React.ThHTMLAttributes<HTMLTableCellElement>) {
  return <th className={cn("py-1.5 pr-2 text-left font-medium last:pr-0", className)} {...props} />;
}
