import React from "react";
import { X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { cn } from "@/lib/cn";
import { controlSizeClasses, type ControlSize } from "./controlSize";
import { Icon } from "./Icon";
import { FIELD_CLASS, FOCUS_RING_CLASS } from "./interaction";

export interface InputProps extends Omit<React.InputHTMLAttributes<HTMLInputElement>, "size"> {
  size?: ControlSize;
  /** Show a clear button while the input has content. Defaults to true for text-like inputs. */
  clearable?: boolean;
  /** Render the value in the monospace numeric face (ports, URLs, rule payloads). */
  mono?: boolean;
  /**
   * Extra classes for the wrapper that positions the clear button.
   * Layout classes that should apply to the field as a whole (e.g. `flex-1`,
   * `min-w-0`) belong here rather than in `className`.
   */
  containerClassName?: string;
  clearLabel?: string;
}

const NON_CLEARABLE_TYPES = new Set(["password", "file", "hidden", "checkbox", "radio"]);

function hasContent(value: unknown): boolean {
  return String(value ?? "").length > 0;
}

function ClearButton({ label, onClear }: { label: string; onClear: () => void }) {
  return (
    <span
      role="button"
      tabIndex={0}
      aria-label={label}
      title={label}
      onMouseDown={(event) => event.preventDefault()}
      onClick={onClear}
      onKeyDown={(event) => {
        if (event.key !== "Enter" && event.key !== " ") return;
        event.preventDefault();
        onClear();
      }}
      className={cn(
        "absolute top-1/2 right-1.5 flex h-5 w-5 -translate-y-1/2 cursor-pointer items-center justify-center rounded text-fg-muted transition-colors hover:bg-subtle hover:text-fg",
        FOCUS_RING_CLASS
      )}
    >
      <Icon icon={X} />
    </span>
  );
}

export const Input = React.forwardRef<HTMLInputElement, InputProps>(
  (
    {
      className,
      containerClassName,
      size = "md",
      clearable,
      mono = false,
      clearLabel,
      type = "text",
      value,
      defaultValue,
      onChange,
      onFocus,
      disabled,
      readOnly,
      ...props
    },
    ref
  ) => {
    const { t } = useTranslation();
    const innerRef = React.useRef<HTMLInputElement | null>(null);
    const setRefs = React.useCallback(
      (node: HTMLInputElement | null) => {
        innerRef.current = node;
        if (typeof ref === "function") ref(node);
        else if (ref) (ref as React.MutableRefObject<HTMLInputElement | null>).current = node;
      },
      [ref]
    );
    const [uncontrolledHasValue, setUncontrolledHasValue] = React.useState(() =>
      hasContent(defaultValue)
    );
    const isControlled = value !== undefined;
    const hasValue = isControlled ? hasContent(value) : uncontrolledHasValue;
    const clearEnabled = (clearable ?? !NON_CLEARABLE_TYPES.has(type)) && !disabled && !readOnly;
    const label = clearLabel ?? t("ui.clearInput");

    const syncUncontrolledValue = (nextValue: string) => {
      if (clearEnabled && !isControlled) {
        setUncontrolledHasValue(nextValue.length > 0);
      }
    };

    // Keep uncontrolled state in sync when `defaultValue` changes after mount.
    React.useEffect(() => {
      if (isControlled || !clearEnabled) return;
      setUncontrolledHasValue(hasContent(defaultValue));
    }, [clearEnabled, defaultValue, isControlled]);

    const handleChange = (event: React.ChangeEvent<HTMLInputElement>) => {
      syncUncontrolledValue(event.target.value);
      onChange?.(event);
    };

    const handleFocus = (event: React.FocusEvent<HTMLInputElement>) => {
      // Re-sync after programmatic changes such as form.reset().
      syncUncontrolledValue(event.currentTarget.value);
      onFocus?.(event);
    };

    const handleClear = () => {
      const input = innerRef.current;
      if (!input) return;
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
      setter?.call(input, "");
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.focus();
    };

    const inputElement = (
      <input
        ref={clearEnabled ? setRefs : ref}
        type={type}
        value={value}
        defaultValue={defaultValue}
        disabled={disabled}
        readOnly={readOnly}
        onChange={handleChange}
        onFocus={handleFocus}
        className={cn(
          FIELD_CLASS,
          "w-full",
          controlSizeClasses[size],
          mono && "font-mono-num",
          className,
          clearEnabled && "pr-8"
        )}
        {...props}
      />
    );

    if (!clearEnabled) return inputElement;

    return (
      <div className={cn("relative w-full", containerClassName)}>
        {inputElement}
        {hasValue ? <ClearButton label={label} onClear={handleClear} /> : null}
      </div>
    );
  }
);
Input.displayName = "Input";
