import type { ReactNode } from "react";

export function RuleToolbar({ children }: { children: ReactNode }) {
  return (
    <div className="relative flex min-h-8 flex-wrap items-center justify-between gap-2 pb-3">
      {children}
      <div
        className="pointer-events-none absolute inset-x-0 bottom-0 h-px bg-line"
        aria-hidden="true"
      />
    </div>
  );
}
