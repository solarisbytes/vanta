import { act, renderHook } from "@testing-library/react";
import type { KeyboardEvent, MouseEvent } from "react";
import { describe, expect, it, vi } from "vitest";
import { useChartHover } from "./useChartHover";

function mouseMove(clientX: number, width = 100): MouseEvent<HTMLElement> {
  const target = {
    getBoundingClientRect: () => ({ left: 0, width }) as DOMRect,
  } as unknown as HTMLElement;
  return { clientX, currentTarget: target } as unknown as MouseEvent<HTMLElement>;
}

function keyDown(key: string): KeyboardEvent<HTMLElement> {
  return { key, preventDefault: vi.fn() } as unknown as KeyboardEvent<HTMLElement>;
}

describe("useChartHover", () => {
  it("maps pointer x to equal buckets and ignores unobserved slots", () => {
    const { result } = renderHook(() => useChartHover({ count: 10, limit: 5, mapping: "bucket" }));

    act(() => result.current.containerProps.onMouseMove(mouseMove(45)));
    expect(result.current.activeIndex).toBe(4);

    act(() => result.current.containerProps.onMouseMove(mouseMove(70)));
    expect(result.current.activeIndex).toBeNull();

    act(() => result.current.containerProps.onMouseLeave());
    expect(result.current.activeIndex).toBeNull();
  });

  it("picks the nearest sample on edge-to-edge series", () => {
    const { result } = renderHook(() => useChartHover({ count: 5, mapping: "nearest" }));

    act(() => result.current.containerProps.onMouseMove(mouseMove(0)));
    expect(result.current.activeIndex).toBe(0);

    act(() => result.current.containerProps.onMouseMove(mouseMove(50)));
    expect(result.current.activeIndex).toBe(2);

    act(() => result.current.containerProps.onMouseMove(mouseMove(100)));
    expect(result.current.activeIndex).toBe(4);
  });

  it("ignores pointer movement when mapping is disabled", () => {
    const { result } = renderHook(() => useChartHover({ count: 5, mapping: "none" }));

    act(() => result.current.containerProps.onMouseMove(mouseMove(50)));
    expect(result.current.activeIndex).toBeNull();

    act(() => result.current.hitProps(3).onMouseEnter());
    expect(result.current.activeIndex).toBe(3);
  });

  it("clears the active sample when the data range changes", () => {
    const { result, rerender } = renderHook((props) => useChartHover(props), {
      initialProps: { count: 5, limit: 5, resetKey: "day-1" },
    });

    act(() => result.current.hitProps(2).onMouseEnter());
    expect(result.current.activeIndex).toBe(2);

    rerender({ count: 5, limit: 5, resetKey: "day-2" });
    expect(result.current.activeIndex).toBeNull();

    act(() => result.current.hitProps(4).onMouseEnter());
    expect(result.current.activeIndex).toBe(4);

    rerender({ count: 5, limit: 2, resetKey: "day-2" });
    expect(result.current.activeIndex).toBeNull();
  });

  it("keeps a single tab stop and moves it with the arrow keys", () => {
    const { result } = renderHook(() => useChartHover({ count: 5 }));
    const buttons = Array.from({ length: 5 }, () => document.createElement("button"));
    buttons.forEach((button, index) => result.current.hitProps(index).ref(button));

    expect(result.current.hitProps(0).tabIndex).toBe(0);
    expect(result.current.hitProps(1).tabIndex).toBe(-1);

    act(() => result.current.hitProps(1).onFocus());
    expect(result.current.activeIndex).toBe(1);
    expect(result.current.hitProps(1).tabIndex).toBe(0);
    expect(result.current.hitProps(0).tabIndex).toBe(-1);

    const endFocus = vi.spyOn(buttons[4], "focus");
    act(() => result.current.containerProps.onKeyDown(keyDown("ArrowRight")));
    expect(result.current.activeIndex).toBe(2);

    act(() => result.current.containerProps.onKeyDown(keyDown("End")));
    expect(result.current.activeIndex).toBe(4);
    expect(endFocus).toHaveBeenCalled();

    act(() => result.current.containerProps.onKeyDown(keyDown("Home")));
    expect(result.current.activeIndex).toBe(0);
  });
});
