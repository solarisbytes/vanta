---
description: Frontend UI, Tailwind CSS v4, and interaction conventions for Vanta (src/**)
---

# Frontend & UI Rules (`src/**`)

## Visual Language (macOS Native Minimalism — Anti-AI-Slop)

- **Design North Star**: OrbStack / Surge macOS native density + Linear monochrome high-contrast primary actions.
- Use semantic Design Tokens defined in `src/styles/globals.css` (`bg-canvas`, `bg-sidebar`, `bg-card`, `bg-elevated`, `bg-subtle`, `bg-input`, `focus:bg-input-focus`, `border-line`, `border-line-strong`, `text-fg`, `text-fg-secondary`, `text-fg-muted`, `bg-primary`, `text-primary-fg`, `text-accent`, `bg-accent-soft`) instead of scattering raw light/dark pairs.
- **Strictly banned AI-slop patterns**:
  - **No Tailwind `indigo-*`, `purple-*`, or `violet-*` classes** anywhere in `src/`. Use `bg-primary`/`text-primary-fg` (monochrome black/white) for primary CTAs and `--accent` (macOS System Blue `#007AFF`/`#0A84FF`) sparingly for switches, focus rings, progress bars, and small active indicators.
  - **No decorative gradients or glowing card borders**: keep cards on `1px` neutral hairline borders (`border-line` / `border-line-strong`) and `rounded-lg` (`8px`) panels / `rounded-md` (`6px`) controls; indicate active selection via elevated neutral surface + compact `text-accent` check/dot.
  - **No verbose marketing/explanatory subtitles** under every `PageHeader` title or section heading, no decorative `Sparkles` icons, and no icon-before-every-label clutter.
- Preserve the translucent macOS sidebar (`bg-sidebar backdrop-blur-xl`), `1px` hairline borders (`border-line`), and `data-tauri-drag-region` top bar with macOS Traffic Lights safe area.
- Support `light`, `dark`, and `system` themes on every new surface and control; verify contrast in both modes.
- Reuse primitives in `src/components/ui/` (`Button`, `Input`, `Textarea`, `Select`, `Switch`, `Badge`, `SegmentedControl`, `PageHeader`, `ConfirmDialog`, `Modal`, `RightDrawer`, `ToastViewport`, and the composites below). Keep the stack lightweight on Tailwind CSS v4 + `lucide-react` (avoid heavy component suites like MUI or AntD).
- **One focal element per view**: give the page's primary answer (status, current value, current object) the largest type on screen; demote metadata to `11px` muted text or a collapsed detail. Never give every stat, status and metadata block the same weight.
- **Group with space and type, not boxes**: avoid `Card`-in-`Card` nesting, card grids for plain lists, and card-wrapped consoles/logs. Prefer full-bleed rows, hairline dividers, and generous vertical spacing.
- **Color is a budget**: at rest the chrome is monochrome. Reserve accent and status hues for controls with state and for exceptions that need the user to act; do not paint a colored dot or label on every status.

## Typography & Semantic Colors

### Type scale (no arbitrary px sizes)

Use the tokens from `src/styles/globals.css`; never write `text-[11px]`, `text-[13px]`, `text-[10px]`, `text-sm`, or any other arbitrary px size (Tailwind's default `text-xs` is 12px and is used alongside the custom tokens):

| Token                                                                      | Size                | Use for                                                        |
| -------------------------------------------------------------------------- | ------------------- | -------------------------------------------------------------- |
| `text-caption`                                                             | 11px                | metadata, badges, column headers, field labels, hints          |
| `text-xs`                                                                  | 12px                | dense list rows, inputs/selects at `sm`, compact controls      |
| `text-body`                                                                | 13px                | default body, button labels, row titles, descriptions          |
| `text-title`                                                               | 14px                | `PageHeader` title, dialog titles, month/section titles        |
| `text-display-xs` / `text-display-sm` / `text-display` / `text-display-lg` | 15 / 20 / 26 / 34px | hero and stat numerals only (set `leading-*` at the call site) |

- When adding a new `--text-*` token, register it in `extendTailwindMerge({ extend: { theme: { text: [...] } } })` in `src/lib/cn.ts` so `tailwind-merge` does not treat it as a color.
- Numbers/machine text: render them with `<Num>` (monospace + tabular). `Num` takes `as` for block-level hosts (`pre`, `code`, `kbd`, `dd`, `ol`, `ul`, `div`, `p`). For primitives whose content is a value — `Input`, `Select`, `Textarea`, `Badge`, `TextButton` — pass the `mono` prop. `font-mono-num` must not appear outside `src/components/ui/` primitives; reserve plain `tabular-nums` for prose numbers inside sentences.
- Latency: use `<LatencyValue delay timeoutLabel pendingLabel />` (from `ui/Num.tsx`), which pairs `formatLatency` with `getLatencyColor` (`<150ms` success, `150–399ms` warning, `>=400ms` danger, `0`/failed = danger timeout, `null` = muted/fallback). Never re-implement latency text or tone in a component.
- All formatting (bytes, speed, latency, uptime, clock, datetime, percent) lives in `src/lib/format.ts`; local calendar-date keys live in `src/lib/date.ts`. Component-local helpers are only for business-specific multi-line transforms, never for units or number shapes.

### Icons (no hand-written size classes)

- Render lucide glyphs through `<Icon icon={Search} size="sm" />`. Size tiers are `xs` 12 / `sm` 14 (default) / `md` 16 / `lg` 20 / `xl` 28 (empty-state illustration only). Never write `h-3.5 w-3.5`, `h-4 w-4`, etc. on an icon.
- Icons are decorative (`aria-hidden`) by default; pass `aria-hidden={false}` only when the glyph carries meaning the label does not.
- When an icon arrives as a prop/array value (polymorphic `icon?: LucideIcon`), type it as `LucideIcon` and pass it to `<Icon icon={...} />`. For raw `<svg>` or non-lucide marks use `iconClass(size, className)`.
- Never name a local variable `Icon` in a file that imports `@/components/ui`'s `Icon`; use `StatusIcon`/`OptionIcon`/`IconGlyph`.

## Controls, Rows & Page Composition

### Control scale

`src/components/ui/controlSize.ts` owns the single control scale — 24 / 28 / 32 / 36px (`xs`/`sm`/`md`/`lg`) shared by `Button`, `Input`, `Select`, `SearchInput` and `DatePicker`, with paired type (`text-caption`/`text-xs`/`text-body`). Use `controlSizeClasses[size]` for form fields and `Button`'s `size` (plus `icon-xs`/`icon`/`icon-md`/`icon-lg` for square icon buttons) instead of inline `h-8 px-3 text-xs`.

### Interaction constants

Import from `src/components/ui/interaction.ts` instead of writing the states by hand:

- `FOCUS_RING_CLASS` — focus ring for buttons, rows, switches, chips.
- `FOCUS_RING_INSET_CLASS` — same ring drawn inside full-bleed rows / overlay buttons.
- `DISABLED_CLASS` — disabled pointer/opacity treatment.
- `FIELD_CLASS` — border/surface/focus-halo/disabled shell for inputs, selects, textareas and date pickers.

### Composites

- **Page skeleton**: `PageContainer` → `PageHeader` (page actions go in `ToolbarGroup`) → `Toolbar` / `ToolbarGroup` for filter+action rows → content. Do not hand-roll `flex flex-wrap items-center justify-between` rows.
- **Lists**: `ListGroup` + `ListRow` (50px, dense 44px) for full-bleed rows; `ListHeaderRow` + `LIST_GRID_ROW_CLASS` for grid/virtualized column lists (header bar and row chrome).
- **Detail rows** (settings, title+description+trailing control, clickable rows): `DetailRow` / `DetailSwitchRow` / `DetailDivider` from `ui`; `components/settings/SettingsRow.tsx` only re-exports them under settings names.
- **Empty states**: `EmptyState` (optional `icon`, optional `action`, default `py-12`; override only the padding/ring with `className`) instead of ad-hoc `text-center text-xs` blocks.
- **Drawers**: `RightDrawer` (never a hand-rolled `Modal align="right"` + `ModalHeader`) with its `footer` prop for actions and `DrawerSections` + `DrawerSection` (title + count badge + description) for the body.
- **Alerts/banners**: `InlineAlert` with `variant` + `action` for inline notices (warnings, unsaved bars, load errors) instead of bespoke bordered banner divs.

### Raw elements

Raw `<button>`/`<input>`/`<select>`/`<textarea>`/`<table>` must not appear outside `src/components/ui/`. Bespoke chrome that cannot use `Button`/`TextButton`/`RowOverlayButton` (sidebar nav rows, chart hit areas) composes `UnstyledButton`, which supplies `type="button"` and the shared focus ring. When no primitive fits, add it to `src/components/ui/` (and export it from `ui/index.tsx`) instead of re-implementing it on a page.

## Interaction & Performance

- Use optimistic updates with Toast error feedback when toggling modes, proxies, or profiles.
- Require `ConfirmDialog` secondary confirmation for all destructive or service-interrupting actions (deleting profiles, stopping the core, closing all connections, clearing logs).
- Virtualize large or streaming lists (`Connections`, `Rules`, `Logs`) with `@tanstack/react-virtual` and cap in-memory buffers to prevent memory leaks during long sessions.
- Keep `pnpm-workspace.yaml` (`allowBuilds.esbuild: true`) intact when managing packages with `pnpm`.
- Component tests run on Vitest + Testing Library (`pnpm test`, config in `vitest.config.ts`, setup in `src/test/setup.ts`). Keep them deterministic: `i18n` is pinned to `zh-CN` in the setup file, mock IPC at the `@/services/tauri` boundary, and assert on roles/labels rather than CSS classes.
