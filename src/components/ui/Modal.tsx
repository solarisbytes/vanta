import React from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { X } from "lucide-react";
import { cn } from "@/lib/cn";
import { Button } from "./Button";
import { Icon } from "./Icon";
import {
  isTopModal,
  modalZIndex,
  modalStackVersion,
  pushModal,
  removeModal,
  subscribeModalStack,
} from "./modalStack";

const FOCUSABLE_SELECTOR =
  'a[href], button:not([disabled]), textarea:not([disabled]), input:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])';

export function Modal({
  open,
  onClose,
  children,
  className,
  align = "center",
  ariaLabel,
  ariaLabelledBy,
  closeOnBackdrop = true,
  closeDisabled = false,
}: {
  open: boolean;
  onClose: () => void;
  children: React.ReactNode;
  className?: string;
  align?: "center" | "top" | "right";
  ariaLabel?: string;
  ariaLabelledBy?: string;
  closeOnBackdrop?: boolean;
  closeDisabled?: boolean;
}) {
  const panelRef = React.useRef<HTMLDivElement>(null);
  const onCloseRef = React.useRef(onClose);
  const closeDisabledRef = React.useRef(closeDisabled);
  const restoreFocusRef = React.useRef<HTMLElement | null>(null);
  const prevOpenRef = React.useRef(false);
  const isRight = align === "right";
  const modalId = React.useId();
  React.useSyncExternalStore(subscribeModalStack, modalStackVersion, modalStackVersion);
  const zIndex = modalZIndex(modalId);
  const [rendered, setRendered] = React.useState(open);
  const [entered, setEntered] = React.useState(false);

  // Capture the trigger before commit moves focus (autoFocus / initial focus)
  if (open && !prevOpenRef.current) {
    restoreFocusRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
  }
  prevOpenRef.current = open;

  React.useEffect(() => {
    onCloseRef.current = onClose;
    closeDisabledRef.current = closeDisabled;
  });

  React.useEffect(() => {
    if (open) {
      setRendered(true);
      let raf2 = 0;
      const raf1 = requestAnimationFrame(() => {
        raf2 = requestAnimationFrame(() => setEntered(true));
      });
      return () => {
        cancelAnimationFrame(raf1);
        cancelAnimationFrame(raf2);
      };
    }
    setEntered(false);
    const reduceMotion = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
    const exitMs = isRight ? 300 : 200;
    const timer = window.setTimeout(() => setRendered(false), reduceMotion ? 0 : exitMs);
    return () => window.clearTimeout(timer);
  }, [open, isRight]);

  React.useEffect(() => {
    if (!open) return;
    pushModal(modalId);
    const panel = panelRef.current;
    if (panel && !panel.contains(document.activeElement)) {
      const first = panel.querySelector<HTMLElement>(FOCUSABLE_SELECTOR);
      (first ?? panel).focus();
    }
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (!isTopModal(modalId)) return;
        e.preventDefault();
        if (closeDisabledRef.current) return;
        onCloseRef.current();
        return;
      }
      if (e.key !== "Tab" || !panel || !isTopModal(modalId)) return;
      const items = Array.from(panel.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
        (el) => el.getClientRects().length > 0
      );
      if (items.length === 0) {
        e.preventDefault();
        panel.focus();
        return;
      }
      const first = items[0];
      const last = items[items.length - 1];
      const active = document.activeElement;
      if (active instanceof Node && !panel.contains(active)) {
        e.preventDefault();
        (e.shiftKey ? last : first).focus();
      } else if (e.shiftKey && (active === first || active === panel)) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && active === last) {
        e.preventDefault();
        first.focus();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      const wasTop = isTopModal(modalId);
      removeModal(modalId);
      window.removeEventListener("keydown", handleKeyDown);
      const restoreTarget = restoreFocusRef.current;
      if (wasTop && restoreTarget?.isConnected && !restoreTarget.closest("[inert]")) {
        restoreTarget.focus();
      }
    };
  }, [open, modalId]);

  const visible = open && entered;
  if (!open && !rendered) return null;

  return createPortal(
    <div
      data-state={visible ? "open" : "closed"}
      inert={!open}
      aria-hidden={!open}
      style={{ zIndex }}
      className={cn(
        "modal-overlay fixed inset-0 z-50 flex bg-black/40 backdrop-blur-xs",
        !visible && "pointer-events-none",
        align === "center" && "items-center justify-center p-4",
        align === "top" && "items-start justify-center px-4 pt-[14vh]",
        align === "right" && "justify-end"
      )}
      // Close on press rather than click: when an input inside the dialog has focus,
      // WebKit can swallow the synthesized click while the press already belonged to the backdrop.
      onPointerDown={(event) => {
        if (closeOnBackdrop && !closeDisabled && event.target === event.currentTarget) {
          onClose();
        }
      }}
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-label={ariaLabel}
        aria-labelledby={ariaLabelledBy}
        tabIndex={-1}
        data-state={visible ? "open" : "closed"}
        onClick={(e) => e.stopPropagation()}
        className={cn(
          "modal-panel rounded-lg border border-line-strong bg-elevated shadow-2xl outline-none",
          !visible && "pointer-events-none",
          isRight && "modal-panel-right",
          className
        )}
      >
        {children}
      </div>
    </div>,
    document.body
  );
}

export function ModalHeader({
  title,
  subtitle,
  leading,
  trailing,
  onClose,
  closeLabel,
  closeDisabled = false,
  className,
}: {
  title: React.ReactNode;
  subtitle?: React.ReactNode;
  leading?: React.ReactNode;
  trailing?: React.ReactNode;
  onClose: () => void;
  closeLabel?: string;
  closeDisabled?: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  const resolvedCloseLabel = closeLabel ?? t("ui.close");

  return (
    <div
      className={cn(
        "flex shrink-0 items-center justify-between gap-3 border-b border-line px-5 py-3.5",
        className
      )}
    >
      <div className="flex min-w-0 items-center gap-2">
        {leading}
        <div className="min-w-0">
          <div className="flex min-w-0 items-center gap-2 text-title font-semibold text-fg">
            <h2 className="truncate">{title}</h2>
            {trailing}
          </div>
          {subtitle && <div className="mt-0.5 text-caption text-fg-muted">{subtitle}</div>}
        </div>
      </div>
      <Button
        size="icon"
        variant="ghost"
        aria-label={resolvedCloseLabel}
        disabled={closeDisabled}
        onClick={onClose}
      >
        <Icon icon={X} size="md" />
      </Button>
    </div>
  );
}

export function ModalFooter({
  children,
  className,
}: {
  children: React.ReactNode;
  className?: string;
}) {
  return (
    <div
      className={cn(
        "flex shrink-0 items-center justify-end gap-2 border-t border-line px-5 py-3",
        className
      )}
    >
      {children}
    </div>
  );
}
