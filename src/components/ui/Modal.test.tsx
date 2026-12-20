import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { Modal } from "./Modal";

function renderModal(open: boolean, onClose = vi.fn()) {
  const ui = render(
    <Modal open={open} onClose={onClose} ariaLabel="测试弹窗">
      <div>content</div>
    </Modal>
  );
  return { ...ui, onClose };
}

describe("Modal", () => {
  it("calls onClose once when pressing the backdrop", () => {
    const { onClose } = renderModal(true);
    const overlay = document.querySelector(".modal-overlay");
    expect(overlay).not.toBeNull();
    fireEvent.pointerDown(overlay!);
    fireEvent.click(overlay!);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("keeps the closing modal inert during exit and then unmounts it", async () => {
    const { rerender, onClose } = renderModal(true);
    expect(document.querySelector(".modal-overlay")).not.toBeNull();

    rerender(
      <Modal open={false} onClose={onClose} ariaLabel="测试弹窗">
        <div>content</div>
      </Modal>
    );
    const overlay = document.querySelector(".modal-overlay");
    expect(overlay).not.toBeNull();
    expect(overlay?.getAttribute("data-state")).toBe("closed");
    expect(overlay?.hasAttribute("inert")).toBe(true);
    expect(overlay?.getAttribute("aria-hidden")).toBe("true");

    await waitFor(() => expect(document.querySelector(".modal-overlay")).toBeNull(), {
      timeout: 1000,
    });
  });

  it("closes only the topmost modal on Escape", () => {
    const firstClose = vi.fn();
    const secondClose = vi.fn();
    render(
      <>
        <Modal open onClose={firstClose} ariaLabel="第一个">
          <div>one</div>
        </Modal>
        <Modal open onClose={secondClose} ariaLabel="第二个">
          <div>two</div>
        </Modal>
      </>
    );
    fireEvent.keyDown(window, { key: "Escape" });
    expect(secondClose).toHaveBeenCalledTimes(1);
    expect(firstClose).not.toHaveBeenCalled();
    expect(screen.getAllByRole("dialog")).toHaveLength(2);
  });
});
