/**
 * Client-side settings filter. Each `SettingsSection` renders a label and a
 * body whose direct children are individual rows / blocks (settings rows,
 * dividers, custom status panels). A query keeps a section when its label
 * matches (showing every item) or filters its body items by their text.
 *
 * Returns whether any section remains visible so the page can show an empty
 * state when nothing matches.
 *
 * Note: the filter owns the `hidden` attribute on section elements and on the
 * direct children of their bodies. Settings blocks must not manage `hidden`
 * themselves (conditionally render instead), otherwise the two will fight.
 */
export function applySettingsSearch(root: HTMLElement, rawQuery: string): boolean {
  const query = rawQuery.trim().toLowerCase();
  const active = query !== "";
  const matchesQuery = (text: string) => text.toLowerCase().includes(query);
  let anyVisible = false;

  for (const section of Array.from(root.querySelectorAll<HTMLElement>("[data-settings-section]"))) {
    const label =
      section.querySelector<HTMLElement>("[data-settings-section-label]")?.textContent ?? "";
    const showAll = !active || matchesQuery(label);
    const body = section.querySelector<HTMLElement>("[data-settings-section-body]");

    let sectionVisible = showAll;
    if (body) {
      for (const item of Array.from(body.children) as HTMLElement[]) {
        const matches = showAll || matchesQuery(item.textContent ?? "");
        item.hidden = !matches;
        if (matches) sectionVisible = true;
      }
    }

    section.hidden = !sectionVisible;
    if (sectionVisible) anyVisible = true;
  }

  return anyVisible;
}
