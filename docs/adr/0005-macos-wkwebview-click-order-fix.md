# 0005 — macOS WKWebView click-order workaround

- Status: Accepted

## Context

In Tauri's macOS WKWebView, clicking a button while an `<input>` or `<textarea>`
has focus can deliver `mouseup` before `mousedown` while AppKit tears down the
active text-input session. WebKit then never synthesizes a `click`, forcing the
user to click twice.

## Decision

Install a global capture-phase listener that detects the inverted sequence
(`mouseup` followed within 150 ms by `mousedown` on the same clickable target)
and dispatches a single `click()` only if WebKit does not emit one. Ignore stray
container clicks so they do not erase the pending evidence.

## Consequences

- The workaround is global and must stay narrow: only clickable targets and the
  inverted sequence trigger synthetic clicks.
- Remove it only after verifying the WebKit/AppKit behavior is fixed in the
  Tauri/macOS versions we ship.

## References

- `src/lib/webkitClickFix.ts`
