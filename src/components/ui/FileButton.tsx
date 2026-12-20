import { useRef } from "react";
import type { ComponentProps, ReactNode } from "react";
import { Button } from "./Button";

type FileButtonProps = Omit<ComponentProps<typeof Button>, "onClick" | "type" | "children"> & {
  accept?: string;
  onFileChange: (file: File | undefined) => void;
  children: ReactNode;
};

/** Button that opens the native file picker and reports the chosen file. */
export function FileButton({
  accept,
  onFileChange,
  children,
  variant = "secondary",
  size = "md",
  ...props
}: FileButtonProps) {
  const inputRef = useRef<HTMLInputElement | null>(null);
  return (
    <>
      <input
        ref={inputRef}
        type="file"
        accept={accept}
        className="hidden"
        onChange={(event) => {
          onFileChange(event.target.files?.[0]);
          event.currentTarget.value = "";
        }}
      />
      <Button {...props} size={size} variant={variant} onClick={() => inputRef.current?.click()}>
        {children}
      </Button>
    </>
  );
}
