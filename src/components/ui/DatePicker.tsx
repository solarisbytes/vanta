import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { createPortal } from "react-dom";
import { CalendarDays, ChevronLeft, ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";
import { cn } from "@/lib/cn";
import { controlSizeClasses, type ControlSize } from "./controlSize";
import { Icon } from "./Icon";
import { FIELD_CLASS, FOCUS_RING_CLASS } from "./interaction";
import { Button } from "./Button";
import { localDateKey, parseLocalDateKey } from "@/lib/date";

const WEEKDAY_KEYS = [
  "ui.datePicker.weekdays.sun",
  "ui.datePicker.weekdays.mon",
  "ui.datePicker.weekdays.tue",
  "ui.datePicker.weekdays.wed",
  "ui.datePicker.weekdays.thu",
  "ui.datePicker.weekdays.fri",
  "ui.datePicker.weekdays.sat",
] as const;

const ARROW_DELTAS: Record<string, number> = {
  ArrowLeft: -1,
  ArrowRight: 1,
  ArrowUp: -7,
  ArrowDown: 7,
};

type CalendarCell = {
  key: string;
  year: number;
  month: number;
  day: number;
  inMonth: boolean;
};

function toKey(year: number, month: number, day: number) {
  return localDateKey(new Date(year, month, day));
}

function parseKey(key: string) {
  const date = parseLocalDateKey(key);
  if (!date) return null;
  return { year: date.getFullYear(), month: date.getMonth(), day: date.getDate() };
}

function todayKey() {
  return localDateKey(new Date());
}

function daysInMonth(year: number, month: number) {
  return new Date(year, month + 1, 0).getDate();
}

function buildCells(year: number, month: number): CalendarCell[] {
  const firstWeekday = new Date(year, month, 1).getDay();
  return Array.from({ length: 42 }, (_, index) => {
    const date = new Date(year, month, 1 - firstWeekday + index);
    return {
      key: toKey(date.getFullYear(), date.getMonth(), date.getDate()),
      year: date.getFullYear(),
      month: date.getMonth(),
      day: date.getDate(),
      inMonth: date.getMonth() === month && date.getFullYear() === year,
    };
  });
}

function getDayToneClass(isSelected: boolean, isToday: boolean, inMonth: boolean): string {
  if (isSelected) return "bg-subtle font-semibold text-accent";
  if (isToday) {
    return "font-semibold text-accent ring-1 ring-inset ring-accent/40 hover:bg-subtle";
  }
  if (inMonth) return "text-fg hover:bg-subtle";
  return "text-fg-muted/60 hover:bg-subtle";
}

export function DatePicker({
  value,
  onChange,
  max,
  ariaLabel,
  className,
  size = "md",
}: {
  value: string;
  onChange: (value: string) => void;
  max?: string;
  ariaLabel?: string;
  className?: string;
  size?: ControlSize;
}) {
  const { t, i18n } = useTranslation();
  const effectiveAriaLabel = ariaLabel ?? t("ui.datePicker.selectDate");
  const resolvedLocale = i18n.resolvedLanguage ?? i18n.language;
  const monthFormatter = useMemo(
    () => new Intl.DateTimeFormat(resolvedLocale, { year: "numeric", month: "long" }),
    [resolvedLocale]
  );
  const dayFormatter = useMemo(
    () =>
      new Intl.DateTimeFormat(resolvedLocale, {
        year: "numeric",
        month: "long",
        day: "numeric",
      }),
    [resolvedLocale]
  );

  const maxKey = max ?? "9999-12-31";
  const initial = parseKey(value) ?? parseKey(todayKey())!;

  const [open, setOpen] = useState(false);
  const [view, setView] = useState({ year: initial.year, month: initial.month });
  const [activeDay, setActiveDay] = useState(value);
  const [position, setPosition] = useState<{ left: number; top: number } | null>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const popoverRef = useRef<HTMLDivElement>(null);
  const pendingFocusRef = useRef<string | null>(null);
  const dialogId = useId();

  const today = todayKey();
  const maxDate = parseKey(maxKey);

  const closePicker = (restoreFocus: boolean) => {
    setOpen(false);
    setPosition(null);
    pendingFocusRef.current = null;
    if (restoreFocus) triggerRef.current?.focus();
  };

  const openPicker = () => {
    const selected = parseKey(value);
    let start = selected && value <= maxKey ? selected : null;
    if (!start) {
      const todayParsed = parseKey(today);
      start = todayParsed && today <= maxKey ? todayParsed : maxDate;
    }
    if (!start) return;
    const key = toKey(start.year, start.month, start.day);
    setView({ year: start.year, month: start.month });
    setActiveDay(key);
    pendingFocusRef.current = key;
    setOpen(true);
  };

  const toggle = () => {
    if (open) closePicker(false);
    else openPicker();
  };

  const reposition = useCallback(() => {
    const trigger = triggerRef.current;
    const popover = popoverRef.current;
    if (!trigger || !popover) return;
    const rect = trigger.getBoundingClientRect();
    const width = popover.offsetWidth;
    const height = popover.offsetHeight;
    const margin = 8;
    const left = Math.min(
      Math.max(rect.right - width, margin),
      Math.max(margin, window.innerWidth - width - margin)
    );
    let top = rect.bottom + 6;
    if (top + height > window.innerHeight - margin) {
      top = rect.top - height - 6;
    }
    setPosition({ left, top: Math.max(margin, top) });
  }, []);

  // Measure and anchor the popover before the first paint.
  useLayoutEffect(() => {
    if (!open) return;
    reposition();
  }, [open, view.year, view.month, reposition]);

  useEffect(() => {
    if (!open) return;
    const handleScrollOrResize = () => reposition();
    window.addEventListener("resize", handleScrollOrResize);
    window.addEventListener("scroll", handleScrollOrResize, true);
    return () => {
      window.removeEventListener("resize", handleScrollOrResize);
      window.removeEventListener("scroll", handleScrollOrResize, true);
    };
  }, [open, reposition]);

  useEffect(() => {
    if (!open) return;
    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (popoverRef.current?.contains(target)) return;
      if (triggerRef.current?.contains(target)) return;
      setOpen(false);
      setPosition(null);
      pendingFocusRef.current = null;
    };
    window.addEventListener("pointerdown", handlePointerDown);
    return () => window.removeEventListener("pointerdown", handlePointerDown);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      closePicker(true);
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [open]);

  // Move focus to the roving day once the grid is on screen.
  useEffect(() => {
    if (!open || !position) return;
    const pending = pendingFocusRef.current;
    if (!pending) return;
    const node = popoverRef.current?.querySelector<HTMLButtonElement>(`[data-date="${pending}"]`);
    if (!node) return;
    node.focus({ preventScroll: true });
    if (document.activeElement === node) pendingFocusRef.current = null;
  }, [open, view.year, view.month, position]);

  const cells = buildCells(view.year, view.month);
  const weeks = Array.from({ length: 6 }, (_, index) => cells.slice(index * 7, index * 7 + 7));
  const monthLabel = monthFormatter.format(new Date(view.year, view.month, 1));

  const isAtMaxMonth =
    maxDate !== null &&
    (view.year > maxDate.year || (view.year === maxDate.year && view.month >= maxDate.month));

  const shiftMonth = (delta: number) => {
    const firstOfMonth = new Date(view.year, view.month + delta, 1);
    const year = firstOfMonth.getFullYear();
    const month = firstOfMonth.getMonth();
    if (
      delta > 0 &&
      maxDate &&
      (year > maxDate.year || (year === maxDate.year && month > maxDate.month))
    ) {
      return;
    }
    const active = parseKey(activeDay) ?? parseKey(today) ?? { day: 1 };
    let day = Math.min(active.day, daysInMonth(year, month));
    let key = toKey(year, month, day);
    if (key > maxKey && maxDate && maxDate.year === year && maxDate.month === month) {
      day = maxDate.day;
      key = toKey(year, month, day);
    }
    setView({ year, month });
    setActiveDay(key);
    pendingFocusRef.current = key;
  };

  const handleDayKeyDown = (event: ReactKeyboardEvent<HTMLButtonElement>, key: string) => {
    const delta = ARROW_DELTAS[event.key];
    if (delta === undefined) return;
    event.preventDefault();
    const current = parseKey(key);
    if (!current) return;
    const target = new Date(current.year, current.month, current.day + delta);
    const nextKey = toKey(target.getFullYear(), target.getMonth(), target.getDate());
    if (nextKey > maxKey) return;
    if (target.getFullYear() !== view.year || target.getMonth() !== view.month) {
      setView({ year: target.getFullYear(), month: target.getMonth() });
    }
    setActiveDay(nextKey);
    pendingFocusRef.current = nextKey;
    const node = popoverRef.current?.querySelector<HTMLButtonElement>(`[data-date="${nextKey}"]`);
    if (node) {
      node.focus({ preventScroll: true });
      pendingFocusRef.current = null;
    }
  };

  const handlePopoverKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      closePicker(true);
      return;
    }
    if (event.key !== "Tab") return;
    const focusables = Array.from(
      event.currentTarget.querySelectorAll<HTMLElement>("button:not([disabled])")
    ).filter((element) => element.tabIndex >= 0);
    if (focusables.length === 0) return;
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    const active = document.activeElement;
    if (event.shiftKey && active === first) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && active === last) {
      event.preventDefault();
      first.focus();
    }
  };

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        aria-label={t("ui.datePicker.triggerLabel", {
          label: effectiveAriaLabel,
          date: value.replaceAll("-", "/"),
        })}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={open ? dialogId : undefined}
        onClick={toggle}
        className={cn(
          FIELD_CLASS,
          "inline-flex w-[136px] cursor-pointer items-center justify-between gap-1",
          controlSizeClasses[size],
          "hover:border-accent/40",
          open && "border-accent/65 bg-input-focus ring-2 ring-accent/15",
          className
        )}
      >
        <span className="tabular-nums">{value.replaceAll("-", "/")}</span>
        <Icon icon={CalendarDays} className="text-fg-muted" />
      </button>

      {open &&
        createPortal(
          <div
            ref={popoverRef}
            id={dialogId}
            role="dialog"
            aria-label={effectiveAriaLabel}
            onKeyDown={handlePopoverKeyDown}
            style={{
              left: position ? position.left : 0,
              top: position ? position.top : 0,
              visibility: position ? "visible" : "hidden",
            }}
            className="popover-panel-in popover-surface fixed z-50 w-84 p-3 shadow-xl outline-none"
          >
            <div className="mb-2 flex items-center justify-between gap-2">
              <Button
                size="icon"
                variant="ghost"
                aria-label={t("ui.datePicker.previousMonth")}
                onClick={() => shiftMonth(-1)}
                className="text-fg-secondary"
              >
                <Icon icon={ChevronLeft} size="md" aria-hidden="true" />
              </Button>
              <span aria-live="polite" className="text-title font-semibold tracking-tight text-fg">
                {monthLabel}
              </span>
              <Button
                size="icon"
                variant="ghost"
                aria-label={t("ui.datePicker.nextMonth")}
                disabled={isAtMaxMonth}
                onClick={() => shiftMonth(1)}
                className="text-fg-secondary"
              >
                <Icon icon={ChevronRight} size="md" aria-hidden="true" />
              </Button>
            </div>

            <div className="grid grid-cols-7 justify-items-center pb-1" aria-hidden="true">
              {WEEKDAY_KEYS.map((weekdayKey) => (
                <span key={weekdayKey} className="text-caption font-medium text-fg-muted">
                  {t(weekdayKey)}
                </span>
              ))}
            </div>

            <div
              role="grid"
              aria-label={monthLabel}
              className="grid grid-cols-7 justify-items-center gap-y-1"
            >
              {weeks.map((week, weekIndex) => (
                <div key={weekIndex} role="row" className="contents">
                  {week.map((cell) => {
                    const isSelected = cell.key === value;
                    const isToday = cell.key === today;
                    const isDisabled = cell.key > maxKey;
                    return (
                      <div
                        key={cell.key}
                        role="gridcell"
                        aria-selected={isSelected}
                        className="flex justify-center"
                      >
                        <button
                          type="button"
                          data-date={cell.key}
                          tabIndex={cell.key === activeDay ? 0 : -1}
                          disabled={isDisabled}
                          aria-current={isToday ? "date" : undefined}
                          aria-label={t("ui.datePicker.dayAriaLabel", {
                            date: dayFormatter.format(new Date(cell.year, cell.month, cell.day)),
                            today: isToday ? t("ui.datePicker.todaySuffix") : "",
                          })}
                          onClick={() => {
                            if (cell.key !== value) onChange(cell.key);
                            closePicker(true);
                          }}
                          onFocus={() => setActiveDay(cell.key)}
                          onKeyDown={(event) => handleDayKeyDown(event, cell.key)}
                          className={cn(
                            "flex h-10 w-10 cursor-pointer items-center justify-center rounded-md text-body tabular-nums transition-colors disabled:pointer-events-none disabled:opacity-30",
                            FOCUS_RING_CLASS,
                            getDayToneClass(isSelected, isToday, cell.inMonth)
                          )}
                        >
                          {cell.day}
                        </button>
                      </div>
                    );
                  })}
                </div>
              ))}
            </div>
          </div>,
          document.body
        )}
    </>
  );
}
