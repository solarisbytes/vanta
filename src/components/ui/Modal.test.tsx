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

  it("orders stacked modals by open order and keeps background root inert", async () => {
    const root = document.createElement("div");
    root.id = "root";
    document.body.appendChild(root);
    const firstClose = vi.fn();
    const secondClose = vi.fn();
    try {
      render(
        <>
          <Modal open onClose={firstClose} ariaLabel="底层抽屉">
            <button type="button">底层按钮</button>
          </Modal>
          <Modal open onClose={secondClose} ariaLabel="顶层弹窗">
            <button type="button">顶层一</button>
            <button type="button">顶层二</button>
          </Modal>
        </>
      );
      const overlays = Array.from(document.querySelectorAll<HTMLElement>(".modal-overlay"));
      expect(overlays).toHaveLength(2);
      const z0 = Number(overlays[0].style.zIndex);
      const z1 = Number(overlays[1].style.zIndex);
      expect(z1).toBeGreaterThan(z0);
      expect(root.hasAttribute("inert")).toBe(true);

      fireEvent.keyDown(window, { key: "Escape" });
      expect(secondClose).toHaveBeenCalledTimes(1);
      expect(firstClose).not.toHaveBeenCalled();
    } finally {
      root.remove();
    }
  });

  it("tracks Escape and z-index by open stack even when a portal DOM node stays earlier", () => {
    const xClose = vi.fn();
    const yClose = vi.fn();
    const tree = (xOpen: boolean, yOpen: boolean) => (
      <>
        <Modal open={xOpen} onClose={xClose} ariaLabel="X">
          <div>x</div>
        </Modal>
        <Modal open={yOpen} onClose={yClose} ariaLabel="Y">
          <div>y</div>
        </Modal>
      </>
    );
    const { rerender } = render(tree(true, false));
    rerender(tree(false, true));
    rerender(tree(true, true));

    const overlays = Array.from(document.querySelectorAll<HTMLElement>(".modal-overlay"));
    expect(overlays).toHaveLength(2);
    const [xOverlay, yOverlay] = overlays;
    expect(Number(xOverlay.style.zIndex)).toBeGreaterThan(Number(yOverlay.style.zIndex));

    fireEvent.keyDown(window, { key: "Escape" });
    expect(xClose).toHaveBeenCalledTimes(1);
    expect(yClose).not.toHaveBeenCalled();
  });
});
