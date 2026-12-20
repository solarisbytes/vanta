/**
 * macOS WKWebView workaround:
 * When an <input>/<textarea> is focused in Tauri's macOS WKWebView, clicking a button
 * can occasionally deliver `mouseup` BEFORE `mousedown` while AppKit tears down the
 * active text-input session. Because the order is inverted, WebKit never synthesizes
 * a `click` event, forcing the user to click twice.
 *
 * This global capture-phase listener detects that exact inverted sequence
 * (`mouseup` followed within 150ms by `mousedown` on the same clickable target)
 * and dispatches a single `click()` if WebKit does not emit one itself.
 */
const CLICKABLE_SELECTOR = 'button, a, [role="button"], [role="switch"], [role="tab"]';

function findClickable(target: EventTarget | null): HTMLElement | null {
  if (!(target instanceof Element)) return null;
  const clickable = target.closest(CLICKABLE_SELECTOR);
  if (!(clickable instanceof HTMLElement)) return null;
  if ("disabled" in clickable && (clickable as HTMLButtonElement).disabled) return null;
  return clickable;
}

export function installWebKitClickFix(): void {
  if (typeof window === "undefined") return;

  let pendingUp: { clickable: HTMLElement; time: number } | null = null;
  let lastClick: { clickable: HTMLElement; time: number } | null = null;

  window.addEventListener(
    "click",
    (e) => {
      const clickable = findClickable(e.target);
      if (clickable) {
        lastClick = { clickable, time: performance.now() };
        pendingUp = null;
      }
      // WKWebView can emit a stray click on the button's container right after
      // mouseup, before the real mousedown arrives. Do not let that click erase
      // the pendingUp evidence needed to detect the inverted sequence.
    },
    true
  );

  window.addEventListener(
    "mouseup",
    (e) => {
      if (e.button !== 0) return;
      const clickable = findClickable(e.target);
      pendingUp = clickable ? { clickable, time: performance.now() } : null;
    },
    true
  );

  window.addEventListener(
    "mousedown",
    (e) => {
      if (e.button !== 0 || !pendingUp) return;
      const clickable = findClickable(e.target);
      const now = performance.now();
      const prev = pendingUp;
      pendingUp = null;

      if (!clickable || clickable !== prev.clickable || now - prev.time > 150) {
        return;
      }

      // Inverted sequence detected: mouseup -> mousedown on the same clickable element.
      // Wait a tick; if WebKit didn't synthesize a click, fire it once.
      const triggerTime = now;
      window.setTimeout(() => {
        if (lastClick && lastClick.clickable === clickable && lastClick.time >= triggerTime - 20) {
          return;
        }
        clickable.click();
      }, 0);
    },
    true
  );
}
