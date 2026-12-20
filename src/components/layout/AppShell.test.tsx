import { render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { PageHeader } from "@/components/ui";
import { AppShell } from "./AppShell";

const originalScrollTo = Object.getOwnPropertyDescriptor(Element.prototype, "scrollTo");

beforeEach(() => {
  Element.prototype.scrollTo = () => {};
});

afterEach(() => {
  if (originalScrollTo) {
    Object.defineProperty(Element.prototype, "scrollTo", originalScrollTo);
  } else {
    delete (Element.prototype as { scrollTo?: unknown }).scrollTo;
  }
});

describe("AppShell titlebar portal", () => {
  it("portals PageHeader into the titlebar", () => {
    render(
      <AppShell>
        <PageHeader title="流量" />
      </AppShell>
    );
    const header = document.querySelector("header");
    expect(header?.textContent).toContain("流量");
    expect(screen.getByRole("heading", { name: "流量" })).toBeTruthy();
  });
});
