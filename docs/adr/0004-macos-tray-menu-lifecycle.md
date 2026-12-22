# 0004 — macOS tray menu lifecycle and generations

- Status: Accepted

## Context

A permanently bound `NSStatusItem.menu` routes clicks through the system menu-bar
host and hides them from the app's local event monitor. Menu updates can also
arrive while a menu is open or tracking, and a click queued against an old menu
must not resolve to a node in a newer menu layout.

## Decision

- Keep the `muda` menu alive on the main thread so its `NSMenu` and delegate stay
  valid for as long as `NSStatusItem` references it.
- Do not bind the menu permanently. Bind it temporarily while presenting the
  context menu, and detach it when `NSMenuDidEndTrackingNotification` fires. A
  short safety-net timer detaches it if tracking never starts.
- Tag menu item IDs with a generation. Reuse a generation only when the
  group/node layout behind the item IDs is unchanged; otherwise rebuild with a
  fresh generation and record the changed content under it.
- Intercept status-item clicks with a local event monitor, including replicas on
  secondary displays and fullscreen menu-bar hosts.

## Consequences

- Click handling must resolve positional IDs against the exact generation that
  was clicked.
- In-place updates must be deferred while the menu is open or tracking.
- Platform code must stay on the main thread where AppKit requires it.

## References

- `src-tauri/src/core/tray.rs`
