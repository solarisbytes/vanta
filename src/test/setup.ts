import { cleanup } from "@testing-library/react";
import { afterEach, beforeAll } from "vitest";
import i18n from "@/i18n";

// jsdom reports an English navigator locale; pin the UI language so assertions on
// translated copy stay deterministic across machines.
beforeAll(async () => {
  await i18n.changeLanguage("zh-CN");
});

afterEach(() => {
  cleanup();
});
