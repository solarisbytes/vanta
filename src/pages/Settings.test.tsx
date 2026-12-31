import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { getNodeHealthReport } = vi.hoisted(() => ({ getNodeHealthReport: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, getNodeHealthReport };
});

import { SettingsPage } from "@/pages/Settings";
import { useAppStore } from "@/stores/useAppStore";

// jsdom does not implement scrollIntoView; stub it per test and restore after.
const originalScrollIntoView = Element.prototype.scrollIntoView;

beforeEach(() => {
  Element.prototype.scrollIntoView = vi.fn();
  useAppStore.setState({ settingsSectionFocus: null });
  getNodeHealthReport.mockReset();
});

afterEach(() => {
  Element.prototype.scrollIntoView = originalScrollIntoView;
  vi.restoreAllMocks();
});

function searchSettings(value: string): HTMLInputElement {
  const search = screen.getByRole("textbox", { name: "搜索设置项" }) as HTMLInputElement;
  fireEvent.change(search, { target: { value } });
  return search;
}

function getSection(label: string): HTMLElement {
  return screen.getByText(label).closest("[data-settings-section]") as HTMLElement;
}

function getSectionBody(section: HTMLElement): HTMLElement {
  return section.querySelector("[data-settings-section-body]") as HTMLElement;
}

function findBlock(body: HTMLElement, text: string): HTMLElement {
  return Array.from(body.children).find((el) => el.textContent?.includes(text)) as HTMLElement;
}

describe("SettingsPage", () => {
  it("filters settings sections and items from the header search", async () => {
    render(<SettingsPage />);
    searchSettings("进程识别");

    await waitFor(() => expect(getSection("外观").hidden).toBe(true));
    const generalSection = getSection("常规与内核");
    expect(generalSection.hidden).toBe(false);

    // Rows inside a matching section that don't match are hidden too.
    const body = getSectionBody(generalSection);
    expect(findBlock(body, "开机自动启动").hidden).toBe(true);
    expect(findBlock(body, "进程识别模式").hidden).toBe(false);
  });

  it("shows every item in a section when its label matches", async () => {
    render(<SettingsPage />);
    searchSettings("外观");

    const appearanceSection = getSection("外观");
    await waitFor(() => expect(getSection("常规与内核").hidden).toBe(true));
    expect(appearanceSection.hidden).toBe(false);
    for (const item of Array.from(getSectionBody(appearanceSection).children) as HTMLElement[]) {
      expect(item.hidden).toBe(false);
    }
  });

  it("restores all sections when the query is cleared", async () => {
    render(<SettingsPage />);
    searchSettings("进程识别");
    await waitFor(() => expect(getSection("外观").hidden).toBe(true));

    searchSettings("");

    await waitFor(() => expect(getSection("外观").hidden).toBe(false));
    const body = getSectionBody(getSection("常规与内核"));
    expect(findBlock(body, "开机自动启动").hidden).toBe(false);
  });

  it("shows an empty state and clears the query", async () => {
    render(<SettingsPage />);
    const search = searchSettings("不存在的设置项");

    expect(await screen.findByText("没有找到匹配的设置项")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "清除搜索" }));
    expect(search.value).toBe("");
    expect(screen.queryByText("没有找到匹配的设置项")).toBeNull();
  });

  it("focuses the deep-linked settings row after clearing an active filter", async () => {
    render(<SettingsPage />);
    searchSettings("外观");
    await waitFor(() => expect(getSection("常规与内核").hidden).toBe(true));

    useAppStore.getState().openSettingsSection("find-process-mode");

    const select = screen.getByRole("combobox", { name: "进程识别模式", hidden: true });
    await waitFor(() => expect(document.activeElement).toBe(select));
  });

  it("focuses the deep-linked settings row", () => {
    useAppStore.setState({ settingsSectionFocus: "find-process-mode" });
    render(<SettingsPage />);

    const select = screen.getByRole("combobox", { name: "进程识别模式" });
    expect(document.activeElement).toBe(select);
    expect(useAppStore.getState().settingsSectionFocus).toBeNull();
  });

  it("does not read node health data", async () => {
    render(<SettingsPage />);

    await waitFor(() => expect(screen.getByRole("textbox", { name: "搜索设置项" })).toBeTruthy());
    expect(getNodeHealthReport).not.toHaveBeenCalled();
  });
});
