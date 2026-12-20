import { useTranslation } from "react-i18next";
import { cn } from "@/lib/cn";
import { Select } from "@/components/ui";

export type IntervalLabelKey =
  | "settings.intervals.daily"
  | "settings.intervals.everyTwoDays"
  | "settings.intervals.everyThreeDays"
  | "settings.intervals.weekly"
  | "settings.intervals.everyHours";

export interface IntervalOption {
  value: number;
  labelKey: IntervalLabelKey;
}

const intervalOptions = (values: number[]): IntervalOption[] =>
  values.map((value): IntervalOption => {
    if (value === 24) return { value, labelKey: "settings.intervals.daily" };
    if (value === 48) return { value, labelKey: "settings.intervals.everyTwoDays" };
    if (value === 72) return { value, labelKey: "settings.intervals.everyThreeDays" };
    if (value === 168) return { value, labelKey: "settings.intervals.weekly" };
    return { value, labelKey: "settings.intervals.everyHours" };
  });

export const INTERVAL_OPTIONS_STANDARD = intervalOptions([12, 24, 48, 168]);
export const INTERVAL_OPTIONS_SUBSCRIPTION = intervalOptions([6, 12, 24, 48, 72]);
export const INTERVAL_OPTIONS_BACKUP = intervalOptions([6, 12, 24, 48, 72, 168]);

export function IntervalSelect({
  value,
  options,
  onChange,
  ariaLabel,
  disabled,
  className,
}: {
  value: number;
  options: IntervalOption[];
  onChange: (value: number) => void;
  ariaLabel: string;
  disabled?: boolean;
  className?: string;
}) {
  const { t } = useTranslation();

  return (
    <Select
      className={cn("w-auto shrink-0", className)}
      aria-label={ariaLabel}
      disabled={disabled}
      value={String(value)}
      onChange={(event) => onChange(Number(event.target.value))}
    >
      {options.map((option) => (
        <option key={option.value} value={option.value}>
          {t(option.labelKey, { hours: option.value })}
        </option>
      ))}
    </Select>
  );
}
