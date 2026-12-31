import type { ReactNode } from "react";
import { cn } from "@/lib/cn";
import { FOCUS_RING_INSET_CLASS } from "./interaction";
import { Switch } from "./Switch";

/** Row geometry shared by the static and clickable variants. */
const ROW_CLASS =
  "relative flex items-center justify-between gap-4 px-3 before:absolute before:inset-x-0 before:top-0 before:h-px before:bg-line first:before:hidden";

/** Full-bleed hairline divider between custom detail blocks. */
export function DetailDivider({ children, hidden }: { children: ReactNode; hidden?: boolean }) {
  return (
    <div
      hidden={hidden}
      className="relative before:absolute before:inset-x-0 before:top-0 before:h-px before:bg-line"
    >
      {children}
    </div>
  );
}

/**
 * Title + description row with a trailing control, on the shared 50px row
 * geometry with hairline separators. Clickable rows render as a button.
 */
export function DetailRow({
  id,
  title,
  titleAccessory,
  description,
  descriptionTone = "muted",
  children,
  onClick,
  className,
  hidden,
}: {
  id?: string;
  title: ReactNode;
  titleAccessory?: ReactNode;
  description?: ReactNode;
  descriptionTone?: "muted" | "warning";
  children?: ReactNode;
  onClick?: () => void;
  className?: string;
  hidden?: boolean;
}) {
  const content = (
    <>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2 text-xs leading-5 font-medium text-fg">
          <span className="truncate">{title}</span>
          {titleAccessory}
        </div>
        {description ? (
          <p
            className={cn(
              "mt-0.5 max-w-[560px] text-caption leading-4 text-pretty",
              descriptionTone === "warning" ? "text-warning" : "text-fg-muted"
            )}
          >
            {description}
          </p>
        ) : null}
      </div>
      {children}
    </>
  );

  const rowHeight = description ? "min-h-[50px] py-2.5" : "h-[50px]";

  if (onClick) {
    return (
      <button
        id={id}
        hidden={hidden}
        type="button"
        onClick={onClick}
        className={cn(
          ROW_CLASS,
          "group w-full cursor-pointer text-left transition-colors hover:bg-subtle/40",
          FOCUS_RING_INSET_CLASS,
          rowHeight,
          className
        )}
      >
        {content}
      </button>
    );
  }

  return (
    <div id={id} hidden={hidden} className={cn(ROW_CLASS, rowHeight, className)}>
      {content}
    </div>
  );
}

/** {@link DetailRow} with a trailing switch. */
export function DetailSwitchRow({
  id,
  title,
  description,
  checked,
  onCheckedChange,
  label,
  disabled,
  hidden,
}: {
  id?: string;
  title: string;
  description?: ReactNode;
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
  label?: string;
  disabled?: boolean;
  hidden?: boolean;
}) {
  return (
    <DetailRow id={id} title={title} description={description} hidden={hidden}>
      <Switch
        checked={checked}
        onCheckedChange={onCheckedChange}
        label={label ?? title}
        disabled={disabled}
      />
    </DetailRow>
  );
}
