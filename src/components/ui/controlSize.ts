/**
 * Shared control scale for every interactive control (buttons, inputs, selects,
 * date pickers). Keep height/type/padding here so a size tier can never drift
 * between a button and the field next to it.
 */
export type ControlSize = "xs" | "sm" | "md" | "lg";

/** Height tiers: 24 / 28 / 32 / 36px. */
export const CONTROL_HEIGHT: Record<ControlSize, string> = {
  xs: "h-6",
  sm: "h-7",
  md: "h-8",
  lg: "h-9",
};

/** Type scale paired with {@link CONTROL_HEIGHT}. */
export const CONTROL_TEXT: Record<ControlSize, string> = {
  xs: "text-caption",
  sm: "text-xs",
  md: "text-body",
  lg: "text-body",
};

/** Padding for form fields (inputs, selects, date pickers). */
export const CONTROL_PADDING: Record<ControlSize, string> = {
  xs: "px-2",
  sm: "px-2",
  md: "px-2.5",
  lg: "px-3",
};

/** Padding for text buttons with a label. */
export const BUTTON_PADDING: Record<ControlSize, string> = {
  xs: "px-2",
  sm: "px-2.5",
  md: "px-3",
  lg: "px-3.5",
};

/** Square icon-button sides paired with {@link CONTROL_HEIGHT}. */
export const ICON_BUTTON_SIDE: Record<ControlSize, string> = {
  xs: "w-6",
  sm: "w-7",
  md: "w-8",
  lg: "w-9",
};

/** Combined classes for form fields. */
export const controlSizeClasses: Record<ControlSize, string> = {
  xs: `${CONTROL_HEIGHT.xs} ${CONTROL_PADDING.xs} ${CONTROL_TEXT.xs}`,
  sm: `${CONTROL_HEIGHT.sm} ${CONTROL_PADDING.sm} ${CONTROL_TEXT.sm}`,
  md: `${CONTROL_HEIGHT.md} ${CONTROL_PADDING.md} ${CONTROL_TEXT.md}`,
  lg: `${CONTROL_HEIGHT.lg} ${CONTROL_PADDING.lg} ${CONTROL_TEXT.lg}`,
};

/** Shared minimum width for row-level controls (Selects and action buttons). */
export const CONTROL_MIN_WIDTH_CLASS = "min-w-[88px]";
