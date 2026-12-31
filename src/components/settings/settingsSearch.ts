import React, { createContext, type ReactNode } from "react";

export interface SettingsSectionReport {
  query: string;
  visible: boolean;
}

export interface SettingsSearchState {
  query: string;
  reportVisibility: (instanceId: string, report: SettingsSectionReport | null) => void;
}

export const SettingsSearchContext = createContext<SettingsSearchState>({
  query: "",
  reportVisibility: () => {},
});

type ElementProps = { children?: ReactNode; [key: string]: unknown };

function collectText(value: unknown): string {
  if (typeof value === "string" || typeof value === "number") return String(value);
  if (Array.isArray(value)) return value.map(collectText).filter(Boolean).join(" ");
  if (React.isValidElement(value)) {
    return collectText((value.props as { children?: ReactNode }).children);
  }
  return "";
}

function itemMatches(props: ElementProps, query: string): boolean {
  return collectText([props.title, props.label, props.description, props.children])
    .toLowerCase()
    .includes(query);
}

function isRowLikeElement(node: ReactNode): boolean {
  if (!React.isValidElement(node) || typeof node.type === "string") return false;
  const props = node.props as ElementProps;
  return props.title !== undefined || props.label !== undefined;
}

interface FilterResult {
  nodes: ReactNode[];
  anyVisible: boolean;
}

function filterNodes(children: ReactNode, query: string, showAll: boolean): FilterResult {
  const out: ReactNode[] = [];
  let anyVisible = false;

  for (const child of React.Children.toArray(children)) {
    if (child === null || typeof child === "boolean") continue;
    if (!React.isValidElement(child)) {
      const matches = showAll || collectText(child).toLowerCase().includes(query);
      out.push(child);
      anyVisible = anyVisible || matches;
      continue;
    }

    const element = child as React.ReactElement<ElementProps>;
    const props = element.props;
    if (element.type === React.Fragment) {
      const inner = filterNodes(props.children, query, showAll);
      out.push(React.cloneElement(element, undefined, ...inner.nodes));
      anyVisible = anyVisible || inner.anyVisible;
      continue;
    }

    const hasNestedRows = React.Children.toArray(props.children).some(isRowLikeElement);
    if (typeof element.type === "string" && hasNestedRows) {
      const inner = filterNodes(props.children, query, showAll);
      out.push(React.cloneElement(element, { hidden: !inner.anyVisible }, ...inner.nodes));
      anyVisible = anyVisible || inner.anyVisible;
      continue;
    }

    const matches = showAll || itemMatches(props, query);
    out.push(React.cloneElement(element, { hidden: !matches }));
    anyVisible = anyVisible || matches;
  }

  return { nodes: out, anyVisible };
}

export function buildFilteredSection(
  label: string,
  children: ReactNode,
  rawQuery: string
): { sectionHidden: boolean; children: ReactNode } {
  const query = rawQuery.trim().toLowerCase();
  if (!query) return { sectionHidden: false, children: React.Children.toArray(children) };

  const showAll = label.toLowerCase().includes(query);
  const filtered = filterNodes(children, query, showAll);
  return {
    sectionHidden: !filtered.anyVisible,
    children: filtered.nodes,
  };
}
