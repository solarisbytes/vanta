import React from "react";
import { SectionLabel } from "@/components/ui";

export function focusSettingsControl(id: string): void {
  const target = document.getElementById(id);
  if (!target) return;
  target.scrollIntoView({ block: "center", behavior: "smooth" });
  const control =
    target.querySelector<HTMLElement>("[role='radio'][aria-checked='true']:not([disabled])") ??
    target.querySelector<HTMLElement>("button:not([disabled]), input, textarea, select");
  if (control) control.focus({ preventScroll: true });
}

export function SettingsSection({
  label,
  id,
  trailing,
  children,
}: {
  label: string;
  id?: string;
  trailing?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <section id={id}>
      <div className="mb-2 flex items-center justify-between gap-3">
        <SectionLabel className="outline-none">{label}</SectionLabel>
        {trailing}
      </div>
      <div className="border-y border-line">{children}</div>
    </section>
  );
}
