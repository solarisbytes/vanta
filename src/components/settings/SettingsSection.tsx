import React from "react";
import { SectionLabel } from "@/components/ui";
import { buildFilteredSection, SettingsSearchContext } from "./settingsSearch";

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
  const { query, reportVisibility } = React.useContext(SettingsSearchContext);
  const instanceId = React.useId();
  const filtered = React.useMemo(
    () => buildFilteredSection(label, children, query),
    [label, children, query]
  );
  const sectionVisible = !filtered.sectionHidden;

  React.useEffect(() => {
    reportVisibility(instanceId, { query: query.trim(), visible: sectionVisible });
    return () => reportVisibility(instanceId, null);
  }, [instanceId, query, reportVisibility, sectionVisible]);

  return (
    <section id={id} hidden={!sectionVisible} data-settings-section>
      <div className="mb-2 flex items-center justify-between gap-3">
        <SectionLabel className="outline-none">
          <span data-settings-section-label>{label}</span>
        </SectionLabel>
        {trailing}
      </div>
      <div className="border-y border-line" data-settings-section-body>
        {filtered.children}
      </div>
    </section>
  );
}
