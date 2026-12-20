import { create } from "zustand";
import type { AppState } from "./appState";
import { createCoreSlice } from "./slices/coreSlice";
import { createPolicyDraftSlice } from "./slices/policyDraftSlice";
import { createProfileSlice } from "./slices/profileSlice";
import { createTelemetrySlice } from "./slices/telemetrySlice";
import { createUiSlice } from "./slices/uiSlice";

export type { AppState, AutoDelayTestReason, SettingsSectionId } from "./appState";

export const useAppStore = create<AppState>()((...args) => ({
  ...createUiSlice(...args),
  ...createCoreSlice(...args),
  ...createTelemetrySlice(...args),
  ...createProfileSlice(...args),
  ...createPolicyDraftSlice(...args),
}));
