import React from "react";
import { createPortal } from "react-dom";
import { TitlebarPortalContext } from "./titlebarPortal";

export function PageHeader({
  title,
  description,
  leading,
  actions,
}: {
  title: string;
  description?: string;
  leading?: React.ReactNode;
  actions?: React.ReactNode;
}) {
  const titlebarSlot = React.useContext(TitlebarPortalContext);

  const content = (
    <>
      <div data-tauri-drag-region className="flex min-w-0 items-center gap-2">
        {leading}
        <h1
          data-tauri-drag-region
          className="truncate text-title font-semibold tracking-tight text-fg"
        >
          {title}
        </h1>
        {description && (
          <span data-tauri-drag-region className="shrink-0 text-xs text-fg-muted">
            {description}
          </span>
        )}
      </div>
      {actions && <div className="flex shrink-0 items-center gap-2">{actions}</div>}
    </>
  );

  if (titlebarSlot) {
    return createPortal(content, titlebarSlot);
  }

  return <div className="mb-4 flex flex-wrap items-center justify-between gap-3">{content}</div>;
}
