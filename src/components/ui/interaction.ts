/**
 * Single source of truth for interaction states so focus rings and disabled
 * treatment are identical across every control in the app.
 */

/** Focus ring for interactive elements (buttons, rows, switches, chips). */
export const FOCUS_RING_CLASS =
  "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/40";

/** Same ring, drawn inside the element bounds (full-bleed rows, overlay buttons). */
export const FOCUS_RING_INSET_CLASS =
  "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/40 focus-visible:ring-inset";

/** Disabled treatment for clickable controls. */
export const DISABLED_CLASS = "disabled:pointer-events-none disabled:opacity-45";

/** Shared field shell: border, surface, focus halo, disabled state. */
export const FIELD_CLASS =
  "rounded-md border border-line-strong bg-input text-fg placeholder:text-fg-muted outline-none transition focus:border-accent/65 focus:bg-input-focus focus:ring-2 focus:ring-accent/15 disabled:cursor-not-allowed disabled:opacity-55";
