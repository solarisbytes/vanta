import React from "react";
import { cn } from "@/lib/cn";
import { Modal, ModalFooter, ModalHeader } from "./Modal";

export function RightDrawer({
  open,
  onClose,
  title,
  subtitle,
  leading,
  trailing,
  closeLabel,
  ariaLabel,
  closeOnBackdrop = true,
  closeDisabled = false,
  footer,
  className,
  children,
}: {
  open: boolean;
  onClose: () => void;
  title: React.ReactNode;
  subtitle?: React.ReactNode;
  leading?: React.ReactNode;
  trailing?: React.ReactNode;
  closeLabel?: string;
  ariaLabel?: string;
  closeOnBackdrop?: boolean;
  closeDisabled?: boolean;
  footer?: React.ReactNode;
  className?: string;
  children: React.ReactNode;
}) {
  return (
    <Modal
      open={open}
      onClose={onClose}
      align="right"
      closeOnBackdrop={closeOnBackdrop}
      closeDisabled={closeDisabled}
      ariaLabel={ariaLabel ?? (typeof title === "string" ? title : undefined)}
      className={cn(
        "flex h-full w-full max-w-2xl flex-col rounded-none border-0 border-l border-line-strong",
        className
      )}
    >
      <ModalHeader
        title={title}
        subtitle={subtitle}
        leading={leading}
        trailing={trailing}
        closeLabel={closeLabel}
        closeDisabled={closeDisabled}
        onClose={onClose}
      />
      <div className="min-h-0 flex-1 overflow-y-auto px-5 py-4">{children}</div>
      {footer ? <ModalFooter>{footer}</ModalFooter> : null}
    </Modal>
  );
}
