import { clsx, type ClassValue } from "clsx";
import { extendTailwindMerge } from "tailwind-merge";

const twMerge = extendTailwindMerge({
  extend: {
    theme: {
      // Register the custom caption font-size token so `text-caption` is not
      // mistaken for a text-color class and dropped next to `text-fg-*`.
      text: ["caption", "body", "title", "display-xs", "display-sm", "display", "display-lg"],
    },
  },
});

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}
